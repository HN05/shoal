use shoal_protocol::space_names::SpaceSelector;

use crate::model::Access;
use crate::protocol::CreationOptions;
use crate::scope::Caller;
use crate::stand_in::Fixture;

use super::AddedWorktree;

fn branch(name: &str, options: CreationOptions) -> AddedWorktree {
    AddedWorktree {
        branch: name.into(),
        base: None,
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
            &SpaceSelector::id(&space.id),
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
            &SpaceSelector::id(&chat.id),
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
            &SpaceSelector::id(&space.id),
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
            &selector,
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
            &SpaceSelector::id(&space.id),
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

/// A fixture whose spaces take on issues, which the returned list records,
/// unless `refusing`.
async fn taking_issues(refusing: bool) -> (Fixture, crate::stand_in::links::SetIssues) {
    use crate::stand_in::{
        Supplied,
        links::{NothingLinked, TakenIssues},
    };
    let issues = crate::stand_in::links::SetIssues::default();
    let recorded = issues.clone();
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |supplied| {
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
        .add_worktree_for(&manager.daemon(), &selector, added, None, Caller::root())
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
            &SpaceSelector::id(&space.id),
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
