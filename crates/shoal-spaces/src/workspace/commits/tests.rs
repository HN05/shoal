use crate::forge::numbers::PullNumber;
use crate::scope::Caller;
use crate::stand_in::Fixture;
use crate::time::UnixTime;
use shoal_core::test_support::{commit, git, repository};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_selectors::Selector;
use std::path::Path;

use crate::{
    model::{MadeFor, Workspace},
    protocol::CommitStart,
    state::WorkspaceState,
};
use shoal_protocol::space_names::SpaceSelector;

async fn create(
    manager: &Fixture,
    repo: &RepositoryId,
    parent: Option<&SpaceId>,
    start: CommitStart,
) -> anyhow::Result<Workspace> {
    manager
        .spaces
        .create_commit_workspace(
            &**manager,
            repo.into(),
            (SpaceId::or_root(parent), Caller::root()),
            start,
            Default::default(),
        )
        .await
}

fn head(path: &Path) -> (String, String) {
    (
        git(path, &["rev-parse", "HEAD"]).trim().to_owned(),
        git(path, &["branch", "--show-current"]).trim().to_owned(),
    )
}

#[tokio::test]
async fn a_workspace_at_a_commit_has_no_branch_and_is_named_after_its_start() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let first = git(&checkout, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&checkout, &["tag", "v1.4.0"]);
    std::fs::write(checkout.join("later"), "later\n").unwrap();
    commit(&checkout, "later");
    let main = git(&checkout, &["rev-parse", "HEAD"]).trim().to_owned();
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();

    let at_main = create(&manager, &repo.id, None, CommitStart::Revision(None))
        .await
        .unwrap();
    assert_eq!(at_main.branch(), None);
    assert_eq!(at_main.state, WorkspaceState::Ready);
    assert_eq!(at_main.name, format!("main at {}", &main[..7]));
    assert_eq!(at_main.directory_name(), format!("main-{}", &main[..7]));
    let at = at_main.at().cloned().unwrap();
    assert_eq!(
        (at.commit.as_str(), at.made_for),
        (main.as_str(), Some(MadeFor::Ref("main".into())))
    );
    assert_eq!(head(&at_main.path), (main.clone(), String::new()));
    assert_eq!(
        manager
            .spaces
            .diff_base(&*manager, &SpaceSelector::id(&at_main.id))
            .await
            .unwrap()
            .commit,
        main
    );

    let again = create(&manager, &repo.id, None, CommitStart::Revision(None))
        .await
        .unwrap();
    assert_eq!(again.name, at_main.name);
    assert_eq!(
        again.directory_name(),
        format!("{}-2", at_main.directory_name())
    );

    let tagged = create(
        &manager,
        &repo.id,
        None,
        CommitStart::Revision(Some("v1.4.0".into())),
    )
    .await
    .unwrap();
    assert_eq!(tagged.name, "v1.4.0");
    assert_eq!(tagged.directory_name(), "v1-4-0");
    assert_eq!(
        tagged.at().cloned().unwrap().made_for,
        Some(MadeFor::Ref("v1.4.0".into()))
    );
    assert_eq!(head(&tagged.path).0, first);

    let bare = create(
        &manager,
        &repo.id,
        None,
        CommitStart::Revision(Some(first.clone())),
    )
    .await
    .unwrap();
    assert_eq!(bare.name, first[..7]);
    assert_eq!(bare.at().unwrap().made_for, None);
}

#[tokio::test]
async fn a_tag_only_origin_has_is_fetched_with_its_tags() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let origin = repository(temp.path(), "origin");
    let checkout = temp.path().join("clone");
    git(
        temp.path(),
        &["clone", "-q", origin.to_str().unwrap(), "clone"],
    );
    git(&origin, &["branch", "gone"]);
    git(&checkout, &["fetch", "-q", "origin"]);
    git(&origin, &["branch", "-D", "gone"]);
    git(&checkout, &["tag", "local"]);
    std::fs::write(origin.join("released"), "1\n").unwrap();
    commit(&origin, "released");
    git(&origin, &["tag", "release"]);
    let released = git(&origin, &["rev-parse", "HEAD"]).trim().to_owned();
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = create(
        &manager,
        &repo.id,
        None,
        CommitStart::Revision(Some("release".into())),
    )
    .await
    .unwrap();
    assert_eq!(head(&workspace.path).0, released);
    assert!(git(&checkout, &["branch", "-r", "--list", "origin/gone"]).is_empty());
    assert!(!git(&checkout, &["tag", "--list", "local"]).is_empty());
    assert!(
        create(
            &manager,
            &repo.id,
            None,
            CommitStart::Revision(Some("missing".into()))
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn a_pr_head_is_fetched_from_the_ref_its_forge_serves() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let origin = repository(temp.path(), "origin");
    git(
        temp.path(),
        &["clone", "-q", origin.to_str().unwrap(), "clone"],
    );
    std::fs::write(origin.join("fork"), "fork\n").unwrap();
    commit(&origin, "fork");
    let fork = git(&origin, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&origin, &["update-ref", "refs/pull/812/head", &fork]);
    git(&origin, &["reset", "-q", "--hard", "HEAD~1"]);
    let repo = manager
        .register_repository(
            temp.path().join("clone").to_str().unwrap().into(),
            None,
            None,
        )
        .await
        .unwrap();
    let pull = |commit: &str| {
        CommitStart::PullHead(crate::protocol::PullHead {
            number: PullNumber::new(812),
            reference: "refs/pull/812/head".into(),
            commit: commit.into(),
            base: None,
        })
    };
    let moved = create(&manager, &repo.id, None, pull(&"0".repeat(40))).await;
    assert!(moved.is_err());
    let workspace = create(&manager, &repo.id, None, pull(&fork)).await.unwrap();
    assert_eq!(workspace.name, "pr-812");
    assert_eq!(
        workspace.at().cloned().unwrap().made_for,
        Some(MadeFor::Pr(PullNumber::new(812)))
    );
    assert_eq!(head(&workspace.path), (fork, String::new()));
    assert!(git(&repo.path, &["for-each-ref", "refs/shoal"]).is_empty());
}

#[tokio::test]
async fn a_child_at_its_parents_branch_starts_at_the_parents_commit_without_stacking() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    std::fs::write(parent.path.join("work"), "work\n").unwrap();
    commit(&parent.path, "work");
    let child = create(
        &manager,
        &repo.id,
        Some(&parent.id),
        CommitStart::Revision(Some("parent".into())),
    )
    .await
    .unwrap();
    assert_eq!(head(&child.path).0, head(&parent.path).0);
    assert_eq!(
        child.parent.clone().map(|parent| parent.id),
        Some(parent.id.clone())
    );
    assert_eq!(child.base_worktree, None);
    assert_eq!(head(&parent.path).1, "parent");
}

#[tokio::test]
async fn a_base_that_names_a_space_starts_at_its_branch() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let api = manager
        .create_workspace(&repo.id, "api".into(), None, None, None)
        .await
        .unwrap();
    std::fs::write(api.path.join("work"), "work\n").unwrap();
    commit(&api.path, "work");
    let base = CommitStart::Revision(Some(Selector::from(api.number).to_string()));
    let at = create(&manager, &repo.id, None, base).await.unwrap();
    assert_eq!(head(&at.path).0, head(&api.path).0);
}

#[tokio::test]
async fn its_starting_commit_counts_as_kept_and_later_commits_do_not() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    git(&checkout, &["checkout", "-q", "--detach"]);
    std::fs::write(checkout.join("local"), "local\n").unwrap();
    commit(&checkout, "local");
    let local = git(&checkout, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&checkout, &["checkout", "-q", "main"]);
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = create(&manager, &repo.id, None, CommitStart::Revision(Some(local)))
        .await
        .unwrap();
    let check = manager
        .spaces
        .check_removal(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            crate::removal::InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(check.safe() && check.unsaved_work().is_empty(), "{check:?}");
    assert!(matches!(
        manager
            .spaces
            .cleanup_reason(&*manager, &crate::model::Space::from(workspace.clone()))
            .await,
        crate::model::CleanupReason::Idle { .. }
    ));

    std::fs::write(workspace.path.join("later"), "later\n").unwrap();
    commit(&workspace.path, "later");
    let check = manager
        .spaces
        .check_removal(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            crate::removal::InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert_eq!(check.unpushed_commits, 1);
    assert_eq!(check.unsaved_work().len(), 1, "{check:?}");
}

#[tokio::test]
async fn a_removed_workspace_at_a_commit_is_restored_without_a_branch() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = create(&manager, &repo.id, None, CommitStart::Revision(None))
        .await
        .unwrap();
    std::fs::write(workspace.path.join("later"), "later\n").unwrap();
    commit(&workspace.path, "later");
    let removed_head = head(&workspace.path).0;
    std::fs::write(workspace.path.join("draft"), "draft\n").unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    (manager
        .spaces
        .rename_space(&selector, &"Try the cache".parse().unwrap()))
    .await
    .unwrap();
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            crate::removal::UnsavedWork::All,
            crate::removal::InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(!workspace.path.exists());
    assert!(git(&checkout, &["branch", "--list", &workspace.name]).is_empty());

    let restored = manager
        .restore_workspace(&SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    let reopened = restored.space.into_workspace().unwrap();
    assert_eq!(reopened.branch(), None);
    assert_eq!(reopened.head, workspace.head);
    assert_eq!(reopened.name, "Try the cache");
    assert_eq!(reopened.path.file_name(), workspace.path.file_name());
    assert_eq!(head(&reopened.path), (removed_head, String::new()));
    assert_eq!(
        std::fs::read_to_string(reopened.path.join("draft")).unwrap(),
        "draft\n"
    );
    assert!(git(&checkout, &["branch", "--list", &workspace.name]).is_empty());
}

#[tokio::test]
async fn a_prs_workspace_is_reused_and_moved_to_its_new_head_unless_it_has_work() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let origin = repository(temp.path(), "origin");
    git(
        temp.path(),
        &["clone", "-q", origin.to_str().unwrap(), "clone"],
    );
    let push_head = |file: &str| {
        std::fs::write(origin.join(file), "fork\n").unwrap();
        commit(&origin, file);
        let head = git(&origin, &["rev-parse", "HEAD"]).trim().to_owned();
        git(&origin, &["update-ref", "refs/pull/9/head", &head]);
        head
    };
    let repo = manager
        .register_repository(
            temp.path().join("clone").to_str().unwrap().into(),
            None,
            None,
        )
        .await
        .unwrap();
    let url = "https://forge.example/team/repo/pulls/9".to_owned();
    let open = |commit: String| {
        manager.spaces.open_pull_head(
            &*manager,
            (&repo.id).into(),
            url.clone().parse().unwrap(),
            crate::protocol::PullHead {
                number: PullNumber::new(9),
                reference: "refs/pull/9/head".into(),
                commit: commit.into(),
                base: Some("refs/remotes/origin/main".into()),
            },
            Default::default(),
            Caller::root(),
        )
    };
    let first = push_head("first");
    let opened = open(first.clone()).await.unwrap();
    assert!(!opened.reused);
    let base = git(&repo.path, &["rev-parse", "origin/main"])
        .trim()
        .to_owned();
    assert_eq!(
        manager
            .spaces
            .diff_base(&*manager, &SpaceSelector::id(&opened.workspace.id))
            .await
            .unwrap()
            .commit,
        base
    );
    manager
        .spaces
        .set_active_at(&opened.workspace.id, crate::time::UnixTime::from_seconds(1))
        .await
        .unwrap();
    let again = open(first).await.unwrap();
    assert!(again.reused);
    assert_eq!(again.workspace.id, opened.workspace.id);
    assert!(
        manager.spaces.active_at(&again.workspace.id).await.unwrap()
            > Some(UnixTime::from_seconds(1))
    );

    let second = push_head("second");
    let moved = open(second.clone()).await.unwrap();
    assert_eq!(moved.workspace.id, opened.workspace.id);
    assert_eq!(moved.workspace.at().cloned().unwrap().commit, second);
    assert_eq!(
        moved
            .workspace
            .checkout
            .base()
            .map(|base| base.commit.as_str()),
        Some(second.as_str())
    );
    assert_eq!(head(&moved.workspace.path), (second, String::new()));

    std::fs::write(moved.workspace.path.join("own"), "own\n").unwrap();
    commit(&moved.workspace.path, "own");
    let third = push_head("third");
    open(third).await.unwrap_err();
}

#[tokio::test]
async fn removing_one_switched_onto_a_branch_leaves_that_branch() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    git(&checkout, &["switch", "-q", "-c", "topic"]);
    std::fs::write(checkout.join("topic"), "topic\n").unwrap();
    commit(&checkout, "topic");
    git(&checkout, &["switch", "-q", "main"]);
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = create(
        &manager,
        &repo.id,
        None,
        CommitStart::Revision(Some("topic".into())),
    )
    .await
    .unwrap();
    git(&workspace.path, &["switch", "-q", "topic"]);
    let check = manager
        .spaces
        .check_removal(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            crate::removal::InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert_eq!(check.unpushed_commits, 1, "{check:?}");
    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            crate::removal::UnsavedWork::All,
            crate::removal::InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(!removed.branch_outcome.is_deleted(), "{removed:?}");
    assert!(!git(&checkout, &["branch", "--list", "topic"]).is_empty());
    assert!(
        manager
            .spaces
            .list_kept_branches(&*manager, None)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn reopening_a_prs_workspace_records_the_prs_base() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let origin = repository(temp.path(), "origin");
    git(
        temp.path(),
        &["clone", "-q", origin.to_str().unwrap(), "clone"],
    );
    std::fs::write(origin.join("fork"), "fork\n").unwrap();
    commit(&origin, "fork");
    let head = git(&origin, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&origin, &["update-ref", "refs/pull/5/head", &head]);
    let repo = manager
        .register_repository(
            temp.path().join("clone").to_str().unwrap().into(),
            None,
            None,
        )
        .await
        .unwrap();
    let open = |base: Option<&str>| {
        manager.spaces.open_pull_head(
            &*manager,
            (&repo.id).into(),
            "https://forge.example/team/repo/pulls/5".parse().unwrap(),
            crate::protocol::PullHead {
                number: PullNumber::new(5),
                reference: "refs/pull/5/head".into(),
                commit: head.clone().into(),
                base: base.map(str::to_owned),
            },
            Default::default(),
            Caller::root(),
        )
    };
    let opened = open(None).await.unwrap();
    assert_eq!(opened.workspace.checkout.base_ref(), None);
    let reopened = open(Some("refs/remotes/origin/main")).await.unwrap();
    assert!(reopened.reused);
    assert_eq!(
        reopened.workspace.checkout.base_ref(),
        Some("refs/remotes/origin/main")
    );
    let main = git(&repo.path, &["rev-parse", "origin/main"])
        .trim()
        .to_owned();
    assert_eq!(
        manager
            .spaces
            .diff_base(&*manager, &SpaceSelector::id(&opened.workspace.id))
            .await
            .unwrap()
            .commit,
        main
    );
}

#[tokio::test]
async fn a_restored_prs_workspace_drops_a_base_that_is_gone() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let origin = repository(temp.path(), "origin");
    git(
        temp.path(),
        &["clone", "-q", origin.to_str().unwrap(), "clone"],
    );
    std::fs::write(origin.join("fork"), "fork\n").unwrap();
    commit(&origin, "fork");
    let head = git(&origin, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&origin, &["update-ref", "refs/pull/6/head", &head]);
    let clone = temp.path().join("clone");
    git(
        &clone,
        &["update-ref", "refs/remotes/origin/release", "main"],
    );
    let repo = manager
        .register_repository(clone.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let opened = manager
        .spaces
        .open_pull_head(
            &*manager,
            (&repo.id).into(),
            "https://forge.example/team/repo/pulls/6".parse().unwrap(),
            crate::protocol::PullHead {
                number: PullNumber::new(6),
                reference: "refs/pull/6/head".into(),
                commit: head.clone().into(),
                base: Some("refs/remotes/origin/release".into()),
            },
            Default::default(),
            Caller::root(),
        )
        .await
        .unwrap();
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&opened.workspace.id),
            crate::removal::UnsavedWork::All,
            crate::removal::InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    git(&clone, &["update-ref", "-d", "refs/remotes/origin/release"]);
    let restored = manager
        .restore_workspace(&SpaceSelector::id(&opened.workspace.id))
        .await
        .unwrap()
        .space
        .into_workspace()
        .unwrap();
    assert_eq!(restored.checkout.base_ref(), None);
    assert_eq!(
        manager
            .spaces
            .diff_base(&*manager, &SpaceSelector::id(&restored.id))
            .await
            .unwrap()
            .commit,
        head
    );
}

#[tokio::test]
async fn a_workspace_at_a_commit_takes_no_part_in_a_stack() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let branch = manager
        .create_workspace(&repo.id, "feature".into(), None, None, None)
        .await
        .unwrap();
    let detached = create(&manager, &repo.id, None, CommitStart::Revision(None))
        .await
        .unwrap();
    let as_base = manager
        .spaces
        .set_base_workspace(
            &*manager,
            &SpaceSelector::id(&branch.id),
            Some(detached.name.to_string()),
        )
        .await;
    assert!(as_base.is_err());
    let stacked = manager
        .spaces
        .set_base_workspace(
            &*manager,
            &SpaceSelector::id(&detached.id),
            Some(branch.name.to_string()),
        )
        .await;
    assert!(stacked.is_err());
}

#[tokio::test]
async fn a_parent_of_another_repository_is_refused_before_any_fetch() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let own = repository(temp.path(), "own");
    let origin = repository(temp.path(), "origin");
    git(
        temp.path(),
        &["clone", "-q", origin.to_str().unwrap(), "other"],
    );
    let other = temp.path().join("other");
    git(&origin, &["tag", "remote-only"]);
    let own = manager
        .register_repository(own.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let other_repo = manager
        .register_repository(other.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&own.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let refused = create(
        &manager,
        &other_repo.id,
        Some(&parent.id),
        CommitStart::Revision(Some("remote-only".into())),
    )
    .await;
    assert!(refused.is_err());
    assert!(git(&other, &["tag", "--list", "remote-only"]).is_empty());
}

#[tokio::test]
async fn a_workspace_at_a_commit_goes_below_the_chat_or_workspace_it_names() {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager.chat("planning", "chat", Some(&repo), None).await;
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let start = || CommitStart::Revision(None);
    let below_chat = create(&manager, &repo.id, Some(&chat.id), start())
        .await
        .unwrap();
    let parent_of = |workspace: Workspace| workspace.parent.map(|parent| parent.id);
    assert_eq!(parent_of(below_chat), Some(chat.id.clone()));
    let child = create(&manager, &repo.id, Some(&parent.id), start())
        .await
        .unwrap();
    assert_eq!(parent_of(child), Some(parent.id.clone()));
    let top = create(&manager, &repo.id, None, start()).await.unwrap();
    assert_eq!(
        top.parent.unwrap().id,
        shoal_ids::space_ids::SpaceId::root()
    );
}

fn acting_in(space: Option<&SpaceId>) -> Caller {
    Caller {
        space_id: SpaceId::or_root(space),
        execution: None,
        granted: None,
        access: crate::scope::Access::Full,
        vouched: None,
        device: None,
    }
}

#[tokio::test]
async fn reopening_a_prs_workspace_gives_it_to_its_opener() {
    let manager = Fixture::new().await;
    let temp = manager.root.path();
    let origin = repository(temp, "origin");
    git(temp, &["clone", "-q", origin.to_str().unwrap(), "clone"]);
    std::fs::write(origin.join("fork"), "fork\n").unwrap();
    commit(&origin, "fork");
    let head = git(&origin, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&origin, &["update-ref", "refs/pull/4/head", &head]);
    let clone = temp.join("clone").to_str().unwrap().into();
    let repo = manager
        .register_repository(clone, None, None)
        .await
        .unwrap();
    let first = manager.chat("first", "chat", Some(&repo), None).await;
    let second = manager.chat("second", "chat", Some(&repo), None).await;
    let (manager, repo) = (&manager, &repo);
    let open = |chat: Option<SpaceId>, by_agent: bool| {
        let caller = acting_in(chat.as_ref().filter(|_| by_agent));
        let head = crate::protocol::PullHead {
            number: PullNumber::new(4),
            reference: "refs/pull/4/head".into(),
            commit: head.clone().into(),
            base: None,
        };
        async move {
            let url = "https://forge.example/team/repo/pulls/4".parse().unwrap();
            let new = crate::workspace::NewWorkspace {
                parent: chat.unwrap_or_else(SpaceId::root),
                ..Default::default()
            };
            let opened = (manager.spaces).open_pull_head(
                &**manager,
                (&repo.id).into(),
                url,
                head,
                new,
                &caller,
            );
            opened.await
        }
    };
    let parent_of = |workspace: Workspace| workspace.parent.map(|parent| parent.id);
    let opened = open(Some(first.id.clone()), true).await.unwrap().workspace;
    assert_eq!(parent_of(opened.clone()), Some(first.id.clone()));
    open(Some(second.id.clone()), true).await.unwrap_err();
    let kept = manager.spaces.workspace_by_id(&opened.id).await.unwrap();
    assert_eq!(parent_of(kept), Some(first.id.clone()));
    let reopened = open(Some(second.id.clone()), false).await.unwrap();
    assert_eq!(parent_of(reopened.workspace), Some(second.id.clone()));
    let by_user = open(None, false).await.unwrap().workspace;
    assert_eq!(
        by_user.parent.unwrap().id,
        shoal_ids::space_ids::SpaceId::root()
    );
}

#[tokio::test]
async fn a_chat_opens_no_workspace_at_a_commit_in_another_repository() {
    let manager = Fixture::new().await;
    let mut repos = Vec::new();
    for name in ["repo", "other"] {
        let checkout = repository(manager.root.path(), name);
        let registered = manager.register_repository(checkout.to_str().unwrap().into(), None, None);
        repos.push(registered.await.unwrap());
    }
    let chat = manager
        .chat("planning", "chat", Some(&repos[0]), None)
        .await;
    let other = &repos[1];
    let start = CommitStart::Revision(None);
    create(&manager, &other.id, Some(&chat.id), start)
        .await
        .unwrap_err();
    let head = crate::protocol::PullHead {
        number: PullNumber::new(3),
        reference: "refs/pull/3/head".into(),
        commit: "0000000".into(),
        base: None,
    };
    let new = crate::workspace::NewWorkspace {
        parent: chat.id.clone(),
        ..Default::default()
    };
    let url = "https://forge.example/team/other/pulls/3".parse().unwrap();
    let caller = acting_in(Some(&chat.id));
    let opened =
        (manager.spaces).open_pull_head(&*manager, (&other.id).into(), url, head, new, &caller);
    opened.await.unwrap_err();
    assert!(manager.spaces.list_workspaces().await.unwrap().is_empty());
}

async fn waiting_job_space(manager: &Fixture, repository: &RepositoryId) -> SpaceId {
    let (records, repository) = (manager.spaces.records.clone(), repository.clone());
    (manager.spaces.store)
        .write(move |tx| {
            let name = shoal_protocol::space_names::SpaceName::derive("rust", "ci");
            crate::tasks::record_job_space(tx, &*records, &repository, &name)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_job_whose_claim_is_not_recorded_keeps_waiting_in_its_task_space() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let commit = git(&repo.path, &["rev-parse", "HEAD"]);
    let commit = commit.trim().parse().unwrap();
    let space = waiting_job_space(&manager, &repo.id).await;
    let claim = Box::new(|_: &shoal_store::Write<'_>| anyhow::bail!("no claim"));
    let at = (&commit, None);

    let recorded = (manager.spaces)
        .record_job_workspace(&*manager, &space, &repo.id, "ci-rust", at, claim)
        .await;

    assert!(recorded.is_err());
    assert!(manager.spaces.workspace_by_id(&space).await.is_err());
    let state = manager.spaces.store.state();
    assert!(crate::spaces::space_name(&state, &space).is_some());
}

#[tokio::test]
async fn a_chat_holds_a_pending_worktree_made_at_a_commit() {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let at = git(&checkout, &["rev-parse", "HEAD"]).trim().to_owned();
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager.chat("reader", "chat", Some(&repo), None).await;
    let new = crate::workspace::NewWorkspace {
        held_by: Some(crate::workspace::Holder {
            space: chat.id.clone(),
            access: crate::model::Access::Read,
            hold: Some(crate::model::WorktreeHold::default()),
            builds_on: None,
            replica: None,
        }),
        pending: true,
        ..Default::default()
    };
    let start = CommitStart::Revision(Some(at));

    let held = (manager.spaces)
        .create_at_commit_start(&*manager, (&repo.id).into(), start, new)
        .await
        .unwrap();

    assert_eq!(held.id, chat.id);
    assert_eq!(held.state, WorkspaceState::Preparing);
    let state = manager.store.state();
    let accessors = crate::accesses::records::accessors(&state, &held.repository.worktree.id);
    assert!(
        matches!(accessors.as_slice(), [access] if access.space == chat.id && access.hold),
        "{accessors:?}"
    );
}

#[tokio::test]
async fn a_claimed_jobs_worktree_takes_its_seed_without_waiting_for_a_build() {
    use crate::stand_in::{Supplied, job_records::Claimed, seeds::Recorded};
    use shoal_daemon_base::seed_starts::SeedStart;
    let (recorded, claimed) = (Recorded::default(), Claimed::default());
    let (seeds, jobs) = (recorded.clone(), claimed.clone());
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |supplied| {
        Supplied::alone(supplied);
        supplied.seeds = Box::new(seeds.clone());
        supplied.job_records = Box::new(jobs.clone());
    })
    .await;
    let repo = manager.repository("repo").await;
    let commit = git(&repo.path, &["rev-parse", "HEAD"]);
    let commit = commit.trim().parse().unwrap();
    let space = waiting_job_space(&manager, &repo.id).await;
    let claim = Box::new(|_: &shoal_store::Write<'_>| Ok(()));
    let at = (&commit, None);
    let job = (manager.spaces)
        .record_job_workspace(&*manager, &space, &repo.id, "ci-rust", at, claim)
        .await
        .unwrap();
    claimed.0.lock().unwrap().insert(space);

    let workspace = (manager.spaces)
        .check_out_job_workspace(&*manager, job)
        .await
        .unwrap();

    let worktree = workspace.repository.worktree.id;
    assert_eq!(
        *recorded.starts.lock().unwrap(),
        [(worktree, SeedStart::AtOnce)]
    );
}
