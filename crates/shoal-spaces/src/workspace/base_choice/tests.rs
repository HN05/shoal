use super::*;
use crate::events::{EventKind, SpaceEvent};
use shoal_core::test_support::{git, repository};
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::test_support::{migrated_with, seeds, write};

const MAIN: &str = "refs/heads/main";

/// `work` on branch `work` and `api` on branch `api`, both comparing with
/// main.
fn recorded(tx: &shoal_store::Write<'_>) -> [SpaceId; 2] {
    for (id, branch) in [("work", "work"), ("api", "api")] {
        seeds::ready_workspace(tx, "repo", id, branch).unwrap();
        seeds::base_ref(tx, &id.into(), MAIN).unwrap();
    }
    ["work", "api"].map(SpaceId::from)
}

fn worktree(state: &State, id: &SpaceId) -> WorktreeId {
    shoal_store::spaces::worktree_of(state, id).unwrap()
}

fn branch(reference: &str, name: &str) -> Named {
    Named::Branch {
        reference: reference.into(),
        branch: Some(name.into()),
    }
}

#[test]
fn a_workspace_stacks_on_it_and_compares_with_its_branch() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    let [work, api] = recorded(&tx);
    let state = tx.state();
    let stacked = Planned {
        choice: BaseChoice {
            worktree: Some(worktree(&state, &api)),
            reference: "refs/heads/api".into(),
            merged_head: None,
        },
        owner: Some(api.clone()),
    };
    assert_eq!(
        plan(&state, &work, &Named::Workspace(api.clone())).unwrap(),
        stacked
    );
    // A workspace's branch as a remote names it keeps that ref.
    let remote = plan(&state, &work, &branch("refs/remotes/origin/api", "api")).unwrap();
    assert_eq!(remote.owner, Some(api));
    assert_eq!(remote.choice.worktree, stacked.choice.worktree);
    assert_eq!(remote.choice.reference, "refs/remotes/origin/api");
}

#[test]
fn a_branch_no_workspace_owns_ends_the_stack() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    let [work, api] = recorded(&tx);
    seeds::stack(&tx, &work, &api).unwrap();
    seeds::base_ref(&tx, &work, "refs/heads/api").unwrap();
    let state = tx.state();
    for named in [
        branch("refs/heads/release", "release"),
        Named::Default(MAIN.into()),
    ] {
        let planned = plan(&state, &work, &named).unwrap();
        assert_eq!((planned.owner, planned.choice.worktree), (None, None));
    }
}

#[test]
fn a_stale_ref_without_a_base_workspace_is_a_change_and_the_repaired_one_is_not() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    let [work, _] = recorded(&tx);
    // A merged base's branch, which the stack link no longer names.
    seeds::base_ref(&tx, &work, "refs/heads/merged").unwrap();
    let cleared = plan(&tx.state(), &work, &Named::Default(MAIN.into())).unwrap();
    assert_eq!(
        cleared.choice,
        BaseChoice {
            worktree: None,
            reference: MAIN.into(),
            merged_head: None,
        }
    );

    stack::choose_base(&tx, &work, &cleared.choice, EventCause::Manual).unwrap();

    for named in [Named::Default(MAIN.into()), branch(MAIN, "main")] {
        let error = plan(&tx.state(), &work, &named).unwrap_err();
        assert!(error.to_string().contains("already"), "{error:#}");
    }
    let row = shoal_store::spaces::workspace_row(&tx.state(), &work).cloned();
    assert_eq!(
        row.unwrap()
            .base()
            .map(|base| base.commit.as_str().to_owned()),
        Some("abc".into()),
        "the start stays"
    );
}

#[test]
fn a_base_that_is_the_workspace_builds_on_it_or_lives_elsewhere_is_refused() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    let [work, api] = recorded(&tx);
    seeds::stack(&tx, &api, &work).unwrap();
    seeds::ready_workspace(&tx, "other", "foreign", "foreign").unwrap();
    let state = tx.state();
    for named in [
        Named::Workspace(work.clone()),
        branch("refs/heads/work", "work"),
        Named::Workspace(api),
        Named::Workspace("foreign".into()),
    ] {
        assert!(plan(&state, &work, &named).is_err(), "{named:?}");
    }
}

#[test]
fn a_chosen_base_journals_the_workspace_and_the_ref() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    let [work, api] = recorded(&tx);
    let planned = plan(&tx.state(), &work, &Named::Workspace(api.clone())).unwrap();

    stack::choose_base(&tx, &work, &planned.choice, EventCause::Manual).unwrap();

    let changed = crate::events::newest_of(&tx, &work, &[EventKind::BaseChanged]).unwrap();
    let Some(SpaceEvent::BaseChanged {
        base_workspace,
        base_ref,
    }) = changed.map(|details| details.event)
    else {
        panic!("no base change");
    };
    assert_eq!(
        (base_workspace.map(|base| base.id), base_ref.as_deref()),
        (Some(api), Some("refs/heads/api"))
    );
}

#[tokio::test]
async fn a_named_branch_is_a_local_or_remote_branch_never_a_tag_or_commit() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    git(&repo, &["branch", "release"]);
    git(&repo, &["tag", "v1"]);
    git(
        &repo,
        &[
            "remote",
            "add",
            "upstream",
            "https://forge.example/repo.git",
        ],
    );
    git(&repo, &["update-ref", "refs/remotes/upstream/next", "HEAD"]);
    let head = git(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    for (name, reference, local) in [
        ("main", "refs/heads/main", "main"),
        ("release", "refs/heads/release", "release"),
        ("refs/heads/release", "refs/heads/release", "release"),
        ("upstream/next", "refs/remotes/upstream/next", "next"),
    ] {
        assert_eq!(
            named_branch(&repo, name).await.unwrap(),
            branch(reference, local),
            "{name}"
        );
    }
    for name in ["v1", head.as_str(), "HEAD~0", "missing"] {
        assert!(named_branch(&repo, name).await.is_err(), "{name}");
    }
}
