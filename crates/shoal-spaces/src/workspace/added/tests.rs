use shoal_protocol::space_names::SpaceSelector;
use std::path::PathBuf;

use crate::model::Access;
use crate::protocol::CreationOptions;
use crate::scope::Caller;
use crate::stand_in::Fixture;

use super::AddedWorktree;

fn branch(name: &str, options: CreationOptions) -> AddedWorktree {
    AddedWorktree {
        repository: None,
        sent_from: None,
        linked_from: None,
        start: crate::protocol::WorktreeStart::Branch {
            branch: Some(name.into()),
            base: None,
        },
        path: None,
        git_profile: None,
        issue: None,
        options,
    }
}

#[tokio::test]
async fn a_workspace_adds_a_worktree_it_writes_and_holds_waiting_for_its_setup() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let space = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();

    let added = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&space.id)),
            branch("second", CreationOptions::default()),
            None,
            Caller::root(),
        )
        .await
        .unwrap()
        .workspace;

    let worktree = &added.repository.worktree.id;
    assert_eq!(added.id, space.id);
    assert_ne!(worktree, &space.repository.worktree.id);
    assert!(added.checkout.is_pending(), "its preparation creates it");
    let state = manager.store.state();
    let own = shoal_store::spaces::worktree_of(&state, &space.id);
    assert_eq!(own.as_ref(), Some(&space.repository.worktree.id));
    let accesses = crate::accesses::records::accessors(&state, worktree);
    assert!(
        matches!(accesses.as_slice(),
            [access] if access.space == space.id && access.hold && access.access == Access::Write),
        "{accesses:?}"
    );
}

#[tokio::test]
async fn a_chat_works_in_the_worktree_it_adds_in_the_mode_it_has() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let chat = manager.chat("talk", "chat", Some(&repository), None).await;
    manager.run_agent(&chat.id).await;

    let started = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&chat.id)),
            branch("second", CreationOptions::default()),
            None,
            Caller::root(),
        )
        .await
        .unwrap();

    assert!(
        started.operation.is_some(),
        "its preparation moves the agent"
    );
    assert_eq!(started.workspace.id, chat.id);
    assert_eq!(started.workspace.mode, Some("chat".into()));
    let state = manager.store.state();
    let own = shoal_store::spaces::worktree_of(&state, &chat.id);
    assert_eq!(
        own.as_ref(),
        Some(&started.workspace.repository.worktree.id)
    );
}

#[tokio::test]
async fn a_space_being_removed_adds_no_worktree() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let space = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let _removal = manager.spaces.space_removals.reserve(&space.id).unwrap();

    let refused = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&space.id)),
            branch("second", CreationOptions::default()),
            None,
            Caller::root(),
        )
        .await;

    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("topic is being removed"), "{error}");
    let state = manager.store.state();
    let accesses = crate::accesses::records::of(&state, &space.id);
    assert!(
        matches!(accesses.as_slice(),
            [own] if own.worktree.id == space.repository.worktree.id),
        "{accesses:?}"
    );
}

#[tokio::test]
async fn a_space_adds_two_worktrees_at_once() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let space = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let (selector, daemon) = (SpaceSelector::id(&space.id), manager.daemon());
    let add = |name: &str| {
        let options = CreationOptions {
            skip_setup: true,
            ..Default::default()
        };
        (manager.spaces).add_worktree_for(
            &daemon,
            Some(&selector),
            branch(name, options),
            None,
            Caller::root(),
        )
    };

    let (first, second) = tokio::join!(add("first"), add("second"));

    let (first, second) = (first.unwrap(), second.unwrap());
    assert_ne!(
        first.workspace.repository.worktree.id,
        second.workspace.repository.worktree.id
    );
}

#[tokio::test]
async fn a_held_worktree_takes_its_seed_at_once_and_an_own_one_after_the_build() {
    use crate::stand_in::{Supplied, seeds::Recorded};
    use shoal_daemon_base::seed_starts::SeedStart;
    let recorded = Recorded::default();
    let seeds = recorded.clone();
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |supplied| {
        Supplied::alone(supplied);
        supplied.seeds = Box::new(seeds.clone());
    })
    .await;
    let repository = manager.repository("repo").await;
    let space = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let options = CreationOptions {
        skip_setup: true,
        ..Default::default()
    };

    let added = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&space.id)),
            branch("second", options),
            None,
            Caller::root(),
        )
        .await
        .unwrap()
        .workspace;

    let own = (
        space.repository.worktree.id.clone(),
        SeedStart::AfterPendingBuild,
    );
    let held = (added.repository.worktree.id.clone(), SeedStart::AtOnce);
    assert_eq!(*recorded.starts.lock().unwrap(), [own, held]);
}

async fn taking_issues(refusing: bool) -> (Fixture, crate::stand_in::links::SetIssues) {
    taking_issues_with_config(refusing, crate::stand_in::CONFIG).await
}

async fn taking_issues_with_config(
    refusing: bool,
    config: &str,
) -> (Fixture, crate::stand_in::links::SetIssues) {
    use crate::stand_in::{
        Supplied,
        links::{NothingLinked, TakenIssues},
    };
    let issues = crate::stand_in::links::SetIssues::default();
    let recorded = issues.clone();
    let manager = Fixture::supplying(config, move |supplied| {
        Supplied::alone(supplied);
        let issues = match refusing {
            true => TakenIssues::Refused,
            false => TakenIssues::Recorded(recorded.clone()),
        };
        supplied.links = Box::new(NothingLinked {
            issues,
            ..Default::default()
        });
    })
    .await;
    (manager, issues)
}

fn issue_url() -> crate::forge::items::reference::ItemRef {
    "http://127.0.0.1:1/team/repo/issues/7".parse().unwrap()
}

#[tokio::test]
async fn a_space_takes_on_the_issue_it_adds_a_worktree_for() {
    use shoal_protocol::links::issue::Claim;
    let (manager, issues) = taking_issues(false).await;
    let repository = manager.repository("repo").await;
    let space = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let url = issue_url();
    let selector = SpaceSelector::id(&space.id);
    let added = AddedWorktree {
        issue: Some((url.clone().into(), Claim::Shared)),
        ..branch("second", CreationOptions::default())
    };

    (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&selector),
            added,
            None,
            Caller::root(),
        )
        .await
        .unwrap();

    let taken = (selector, url.into(), Claim::Shared);
    assert_eq!(*issues.lock().unwrap(), [taken]);
}

#[tokio::test]
async fn an_issue_the_space_cannot_take_on_adds_no_worktree() {
    let (manager, _) = taking_issues(true).await;
    let repository = manager.repository("repo").await;
    let space = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let claim = shoal_protocol::links::issue::Claim::Sole;
    let added = AddedWorktree {
        issue: Some((issue_url().into(), claim)),
        ..branch("second", CreationOptions::default())
    };

    let refused = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&space.id)),
            added,
            None,
            Caller::root(),
        )
        .await;

    assert!(refused.is_err());
    let state = manager.store.state();
    let accesses = crate::accesses::records::of(&state, &space.id);
    assert!(
        matches!(accesses.as_slice(),
            [own] if own.worktree.id == space.repository.worktree.id),
        "{accesses:?}"
    );
}

#[tokio::test]
async fn space_0_holds_a_worktree_it_adds_in_the_repository_it_names() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let root = shoal_ids::space_ids::SpaceId::root();
    let options = CreationOptions {
        skip_setup: true,
        ..Default::default()
    };
    let added = AddedWorktree {
        repository: Some(repository.id.clone()),
        ..branch("second", options)
    };

    let started = (manager.spaces)
        .add_worktree_for(&manager.daemon(), None, added, None, Caller::root())
        .await
        .unwrap();

    let worktree = &started.workspace.repository.worktree.id;
    assert_eq!(started.workspace.id, root);
    assert_eq!(started.workspace.repository_id(), &repository.id);
    let state = manager.store.state();
    let accesses = crate::accesses::records::accessors(&state, worktree);
    assert!(
        matches!(accesses.as_slice(),
            [access] if access.space == root && access.hold && access.access == Access::Write),
        "{accesses:?}"
    );
}

#[tokio::test]
async fn space_0_adds_a_worktree_at_the_path_it_names() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let root = shoal_ids::space_ids::SpaceId::root();
    let path = std::fs::canonicalize(manager.root.path())
        .unwrap()
        .join("elsewhere");
    let skipping = CreationOptions {
        skip_setup: true,
        ..Default::default()
    };
    let added = AddedWorktree {
        repository: Some(repository.id.clone()),
        path: Some(path.clone()),
        ..branch("second", skipping)
    };

    let started = (manager.spaces)
        .add_worktree_for(&manager.daemon(), None, added, None, Caller::root())
        .await
        .unwrap();

    assert_eq!(
        (&started.workspace.id, &started.workspace.path),
        (&root, &path)
    );
}

fn at(revision: &str) -> AddedWorktree {
    let skipping = CreationOptions {
        skip_setup: true,
        ..Default::default()
    };
    AddedWorktree {
        start: crate::protocol::WorktreeStart::At(revision.into()),
        ..branch("unnamed", skipping)
    }
}

#[tokio::test]
async fn space_0_holds_a_worktree_it_adds_at_a_commit_where_it_names() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let root = shoal_ids::space_ids::SpaceId::root();
    let path = std::fs::canonicalize(manager.root.path())
        .unwrap()
        .join("at-main");
    let added = AddedWorktree {
        repository: Some(repository.id.clone()),
        path: Some(path.clone()),
        ..at("main")
    };

    let started = (manager.spaces)
        .add_worktree_for(&manager.daemon(), None, added, None, Caller::root())
        .await
        .unwrap();

    let workspace = &started.workspace;
    assert_eq!((workspace.branch(), &workspace.path), (None, &path));
    assert!(workspace.at().is_some(), "{:?}", workspace.head);
    let state = manager.store.state();
    let accesses = crate::accesses::records::accessors(&state, &workspace.repository.worktree.id);
    assert!(
        matches!(accesses.as_slice(), [access] if access.space == root && access.hold),
        "{accesses:?}"
    );
}

#[tokio::test]
async fn a_chat_works_in_the_worktree_it_adds_at_a_commit() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let chat = manager.chat("talk", "chat", Some(&repository), None).await;
    manager.run_agent(&chat.id).await;

    let started = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&chat.id)),
            at("main"),
            None,
            Caller::root(),
        )
        .await
        .unwrap();

    assert!(
        started.operation.is_some(),
        "its preparation moves the agent"
    );
    assert_eq!(started.workspace.id, chat.id);
    assert_eq!(started.workspace.branch(), None);
    assert_eq!(started.workspace.mode, Some("chat".into()));
}

#[tokio::test]
async fn a_space_takes_on_the_issue_of_a_worktree_at_a_commit() {
    let (manager, issues) = taking_issues(false).await;
    let repository = manager.repository("repo").await;
    let root = shoal_ids::space_ids::SpaceId::root();
    let claim = shoal_protocol::links::issue::Claim::Sole;
    let added = AddedWorktree {
        repository: Some(repository.id.clone()),
        issue: Some((issue_url().into(), claim)),
        ..at("main")
    };

    let started = (manager.spaces)
        .add_worktree_for(&manager.daemon(), None, added, None, Caller::root())
        .await
        .unwrap();

    assert_eq!(started.workspace.branch(), None);
    let taken = (SpaceSelector::id(&root), issue_url().into(), claim);
    assert_eq!(*issues.lock().unwrap(), [taken]);
}

fn copy_of(space: &shoal_ids::space_ids::SpaceId) -> AddedWorktree {
    let skipping = CreationOptions {
        skip_setup: true,
        ..Default::default()
    };
    let source = crate::protocol::CopySource {
        workspace: SpaceSelector::id(space),
        checkpoint: None,
    };
    AddedWorktree {
        start: crate::protocol::WorktreeStart::Copy {
            source,
            branch: None,
        },
        ..branch("unnamed", skipping)
    }
}

#[tokio::test]
async fn a_workspace_holds_the_copy_of_another_it_adds() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let holder = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let copied = (manager.create_workspace(&repository.id, "other".into(), None, None, None))
        .await
        .unwrap();
    std::fs::write(copied.path.join("unsaved"), "kept\n").unwrap();

    let started = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&holder.id)),
            copy_of(&copied.id),
            None,
            Caller::root(),
        )
        .await
        .unwrap();

    let workspace = &started.workspace;
    assert_eq!(workspace.id, holder.id);
    assert!(
        workspace.path.join("unsaved").exists(),
        "the copy has its files"
    );
    let state = manager.store.state();
    let accesses = crate::accesses::records::accessors(&state, &workspace.repository.worktree.id);
    assert!(
        matches!(accesses.as_slice(), [access] if access.space == holder.id && access.hold),
        "{accesses:?}"
    );
}

#[tokio::test]
async fn space_0_adds_a_copy_in_the_copied_workspaces_repository() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let copied = (manager.create_workspace(&repository.id, "other".into(), None, None, None))
        .await
        .unwrap();
    let root = shoal_ids::space_ids::SpaceId::root();

    let started = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            None,
            copy_of(&copied.id),
            None,
            Caller::root(),
        )
        .await
        .unwrap();

    assert_eq!(started.workspace.id, root);
    assert_eq!(started.workspace.repository_id(), &repository.id);
}

#[tokio::test]
async fn a_chat_works_in_the_copy_it_adds() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let copied = (manager.create_workspace(&repository.id, "other".into(), None, None, None))
        .await
        .unwrap();
    let chat = manager.chat("talk", "chat", Some(&repository), None).await;
    manager.run_agent(&chat.id).await;

    let started = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&chat.id)),
            copy_of(&copied.id),
            None,
            Caller::root(),
        )
        .await
        .unwrap();

    assert!(
        started.operation.is_some(),
        "its preparation moves the agent"
    );
    assert_eq!(started.workspace.id, chat.id);
    assert_eq!(started.workspace.mode, Some("chat".into()));
}

/// A linked worktree of `repository` on a new branch, which Shoal does not
/// own.
fn outside_worktree(manager: &Fixture, repository: &crate::model::Repository) -> PathBuf {
    let path = manager.root.path().join("outside");
    let arguments = ["worktree", "add", "-b", "outside", path.to_str().unwrap()];
    shoal_core::test_support::git(&repository.path, &arguments);
    path
}

fn adopting(path: PathBuf) -> AddedWorktree {
    AddedWorktree {
        start: crate::protocol::WorktreeStart::Adopt(path),
        ..branch("unnamed", CreationOptions::default())
    }
}

#[tokio::test]
async fn a_workspace_holds_the_worktree_it_adopts_in_place() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let holder = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let path = outside_worktree(&manager, &repository);

    let started = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&holder.id)),
            adopting(path.clone()),
            None,
            Caller::root(),
        )
        .await
        .unwrap();

    let workspace = &started.workspace;
    assert_eq!(workspace.id, holder.id);
    assert_eq!(workspace.path, std::fs::canonicalize(&path).unwrap());
    assert_eq!(
        workspace.branch().map(|branch| branch.as_str()),
        Some("outside")
    );
    let state = manager.store.state();
    let accesses = crate::accesses::records::accessors(&state, &workspace.repository.worktree.id);
    assert!(
        matches!(accesses.as_slice(), [access] if access.space == holder.id && access.hold),
        "{accesses:?}"
    );
}

#[tokio::test]
async fn a_held_worktree_adopted_again_keeps_its_owner_marker() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let holder = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let path = outside_worktree(&manager, &repository);
    let (daemon, selector) = (manager.daemon(), SpaceSelector::id(&holder.id));
    let held = (manager.spaces)
        .add_worktree_for(
            &daemon,
            Some(&selector),
            adopting(path.clone()),
            None,
            Caller::root(),
        )
        .await
        .unwrap()
        .workspace;

    (manager.spaces)
        .add_worktree_for(
            &daemon,
            Some(&selector),
            adopting(path),
            None,
            Caller::root(),
        )
        .await
        .unwrap_err();

    let marker = held.checkout.git_dir().unwrap().join("shoal-workspace");
    let owner = std::fs::read_to_string(marker).unwrap();
    assert_eq!(owner.trim(), held.repository.worktree.id.as_str());
}

#[tokio::test]
async fn a_chat_adopts_no_worktree() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let chat = manager.chat("talk", "chat", Some(&repository), None).await;
    manager.run_agent(&chat.id).await;
    let path = outside_worktree(&manager, &repository);

    let refused = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&chat.id)),
            adopting(path),
            None,
            Caller::root(),
        )
        .await
        .unwrap_err()
        .to_string();

    assert!(
        refused.contains("from your terminal or a workspace"),
        "{refused}"
    );
}

fn copying_linked(path: PathBuf) -> AddedWorktree {
    AddedWorktree {
        start: crate::protocol::WorktreeStart::CopyLinked { path, branch: None },
        ..branch("unnamed", CreationOptions::default())
    }
}

#[tokio::test]
async fn a_workspace_holds_the_copy_of_a_linked_worktree_it_adds() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let holder = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let path = outside_worktree(&manager, &repository);
    std::fs::write(path.join("unsaved"), "kept\n").unwrap();
    let added = AddedWorktree {
        options: CreationOptions {
            skip_setup: true,
            ..Default::default()
        },
        ..copying_linked(path.clone())
    };

    let started = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&holder.id)),
            added,
            None,
            Caller::root(),
        )
        .await
        .unwrap();

    let workspace = &started.workspace;
    assert_eq!(workspace.id, holder.id);
    assert!(workspace.setup_skipped, "it keeps the creation options");
    assert_ne!(workspace.path, path);
    assert!(
        workspace.path.join("unsaved").exists(),
        "the copy has its files"
    );
    assert!(path.join("unsaved").exists(), "the linked worktree stays");
}

#[tokio::test]
async fn space_0_holds_the_copy_of_a_linked_worktree_it_adds() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let root = shoal_ids::space_ids::SpaceId::root();
    let path = outside_worktree(&manager, &repository);
    let added = AddedWorktree {
        repository: Some(repository.id.clone()),
        ..copying_linked(path)
    };

    let started = (manager.spaces)
        .add_worktree_for(&manager.daemon(), None, added, None, Caller::root())
        .await
        .unwrap();

    assert_eq!(started.workspace.id, root);
}

#[tokio::test]
async fn a_linked_worktree_copies_with_no_git_profile_nobody_configured() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let holder = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let added = AddedWorktree {
        git_profile: Some("work".into()),
        ..copying_linked(outside_worktree(&manager, &repository))
    };

    let refused = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&holder.id)),
            added,
            None,
            Caller::root(),
        )
        .await
        .unwrap_err()
        .to_string();

    assert!(refused.contains("work"), "{refused}");
}

#[tokio::test]
async fn a_chat_works_in_the_copy_of_a_linked_worktree_it_adds() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let chat = manager.chat("talk", "chat", Some(&repository), None).await;
    manager.run_agent(&chat.id).await;
    let path = outside_worktree(&manager, &repository);

    let started = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&chat.id)),
            copying_linked(path),
            None,
            Caller::root(),
        )
        .await
        .unwrap();

    assert!(
        started.operation.is_some(),
        "its preparation moves the agent"
    );
    assert_eq!(started.workspace.id, chat.id);
    assert_eq!(started.workspace.mode, Some("chat".into()));
}

#[tokio::test]
async fn a_chat_adds_no_worktree_with_a_git_profile_nobody_configured() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let chat = manager.chat("talk", "chat", Some(&repository), None).await;
    manager.run_agent(&chat.id).await;
    let added = AddedWorktree {
        git_profile: Some("work".into()),
        ..branch("second", CreationOptions::default())
    };

    let refused = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&chat.id)),
            added,
            None,
            Caller::root(),
        )
        .await
        .unwrap_err()
        .to_string();

    assert!(refused.contains("work"), "{refused}");
}

#[tokio::test]
async fn space_0_adds_no_worktree_without_a_repository() {
    let manager = Fixture::new().await;

    let refused = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            None,
            branch("second", CreationOptions::default()),
            None,
            Caller::root(),
        )
        .await;

    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("--repo"), "{error}");
}

#[tokio::test]
async fn a_space_without_a_repository_adds_in_the_one_it_was_sent_from() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let added = AddedWorktree {
        sent_from: Some(repository.id.clone()),
        ..branch("second", skipping())
    };

    let started = (manager.spaces)
        .add_worktree_for(&manager.daemon(), None, added, None, Caller::root())
        .await
        .unwrap();

    assert_eq!(started.workspace.repository_id(), &repository.id);
}

#[tokio::test]
async fn a_chat_without_a_repository_holds_the_worktree_it_adds() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let chat = manager.chat("lead", "orchestrate", None, None).await;
    let added = AddedWorktree {
        repository: Some(repository.id.clone()),
        ..branch("second", skipping())
    };

    let started = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&chat.id)),
            added,
            None,
            Caller::root(),
        )
        .await
        .unwrap();

    assert!(started.operation.is_none(), "the chat moves nowhere");
    assert_eq!(started.workspace.id, chat.id);
    let state = manager.store.state();
    assert_eq!(shoal_store::spaces::worktree_of(&state, &chat.id), None);
}

#[tokio::test]
async fn a_workspace_adds_no_worktree_in_another_repository() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let other = manager.repository("other").await;
    let space = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let added = AddedWorktree {
        repository: Some(other.id.clone()),
        ..branch("second", skipping())
    };

    let refused = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&space.id)),
            added,
            None,
            Caller::root(),
        )
        .await;

    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("leave out --repo"), "{error}");
}

fn skipping() -> CreationOptions {
    CreationOptions {
        skip_setup: true,
        ..Default::default()
    }
}

fn issue_worktree() -> AddedWorktree {
    use shoal_protocol::links::issue::Claim;
    AddedWorktree {
        start: crate::protocol::WorktreeStart::Branch {
            branch: None,
            base: None,
        },
        issue: Some((issue_url().into(), Claim::Sole)),
        ..branch("unused", CreationOptions::default())
    }
}

#[tokio::test]
async fn the_issue_a_space_takes_on_names_the_branch_it_adds() {
    let (manager, _) = taking_issues(false).await;
    let repository = manager.repository("repo").await;
    let space = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let added = issue_worktree();

    let started = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&space.id)),
            added,
            None,
            Caller::root(),
        )
        .await
        .unwrap();

    let title = format!("Issue {}", issue_url());
    let named = shoal_core::launches::workspace::issue_branch(7, &title);
    let branch = started.workspace.branch().map(|branch| branch.as_str());
    assert_eq!(branch, Some(named.as_str()));
}

#[test]
fn the_issue_taken_on_else_the_linked_one_names_the_branch() {
    use shoal_protocol::links::issue::Claim;
    use shoal_protocol::model::{LinkedItem, SpaceLinks};
    let linked: crate::forge::items::reference::ItemRef =
        "http://127.0.0.1:1/team/repo/issues/3".parse().unwrap();
    let links = SpaceLinks {
        issues: vec![LinkedItem {
            url: linked.clone(),
            title: None,
        }],
        ..Default::default()
    };
    let taken = (issue_url().into(), Claim::Sole);

    let named = |taken, links| super::naming_issue(taken, links).map_err(|error| error.to_string());

    assert_eq!(named(Some(&taken), &links), Ok(issue_url().into()));
    assert_eq!(named(None, &links), Ok(linked.into()));
    let none = SpaceLinks::default();
    let unlinked = named(None, &none).unwrap_err();
    assert!(unlinked.contains("link the space's issue"), "{unlinked}");
}

#[tokio::test]
async fn space_0_takes_on_the_issue_that_names_its_branch() {
    use shoal_protocol::links::issue::Claim;
    let (manager, issues) = taking_issues(false).await;
    let repository = manager.repository("repo").await;
    let root = shoal_ids::space_ids::SpaceId::root();
    let added = AddedWorktree {
        repository: Some(repository.id.clone()),
        start: crate::protocol::WorktreeStart::Branch {
            branch: None,
            base: None,
        },
        issue: Some((issue_url().into(), Claim::Sole)),
        ..branch("unused", skipping())
    };

    let started = (manager.spaces)
        .add_worktree_for(&manager.daemon(), None, added, None, Caller::root())
        .await
        .unwrap();

    let title = format!("Issue {}", issue_url());
    let named = shoal_core::launches::workspace::issue_branch(7, &title);
    let branch = started.workspace.branch().map(|branch| branch.as_str());
    assert_eq!(branch, Some(named.as_str()));
    let taken = (SpaceSelector::id(&root), issue_url().into(), Claim::Sole);
    assert_eq!(*issues.lock().unwrap(), [taken]);
}

#[tokio::test]
async fn adding_an_issue_worktree_keeps_a_chat_light_on_a_machine_without_heavy_slots() {
    use shoal_protocol::links::issue::Claim;
    let config = "[machine]\nmax_heavy_agents = 0\n";
    let (manager, issues) = taking_issues_with_config(false, config).await;
    let repository = manager.repository("repo").await;
    let chat = manager.chat("talk", "chat", Some(&repository), None).await;
    manager.run_agent(&chat.id).await;
    let selector = SpaceSelector::id(&chat.id);
    let added = issue_worktree();

    let started = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&selector),
            added,
            None,
            Caller::root(),
        )
        .await
        .unwrap();

    assert_eq!(started.workspace.id, chat.id);
    assert_eq!(started.workspace.mode, Some("chat".into()));
    let taken = (selector, issue_url().into(), Claim::Sole);
    assert_eq!(*issues.lock().unwrap(), [taken]);
}
