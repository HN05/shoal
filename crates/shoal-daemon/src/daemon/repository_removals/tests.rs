use std::fs;

use super::*;
use crate::daemon::test_support::{git, manager, repository};

#[tokio::test]
async fn a_preview_lists_each_space_with_the_work_its_removal_loses() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = (manager.repositories)
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let create = |name: &str| {
        let manager = manager.clone();
        let (id, name) = (repo.id.clone(), name.to_owned());
        async move {
            (manager.create_workspace(&id, name, None, None, None))
                .await
                .unwrap()
        }
    };
    let (worked, clean) = (create("worked").await, create("clean").await);
    for commit in ["one", "two"] {
        fs::write(worked.path.join(commit), commit).unwrap();
        git(&worked.path, &["add", commit]);
        git(&worked.path, &["commit", "-q", "-m", commit]);
    }
    fs::write(worked.path.join("notes.txt"), "draft").unwrap();
    let preview = manager
        .preview_repository_removal((&repo.id).into(), None, false, Caller::root())
        .await
        .unwrap();
    assert_eq!(preview.repository.id, repo.id);
    let work = |id: &shoal_ids::space_ids::SpaceId| {
        (preview.spaces.iter())
            .find(|space| &space.space.id == id)
            .and_then(|space| space.work)
            .unwrap()
    };
    let worked = work(&worked.id);
    assert!(worked.dirty);
    assert_eq!(worked.unpushed_commits, 2);
    assert_eq!(
        work(&clean.id),
        WorktreeWork {
            dirty: false,
            unpushed_commits: 0
        }
    );
}

#[tokio::test]
async fn a_preview_lists_a_held_worktree_under_its_holder_with_its_work() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = (manager.repositories)
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let holder = (manager.create_workspace(&repo.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let added = shoal_spaces::workspace::added::AddedWorktree {
        repository: None,
        sent_from: None,
        linked_from: None,
        start: crate::protocol::WorktreeStart::Branch {
            branch: Some("second".into()),
            base: None,
        },
        path: None,
        git_profile: None,
        issue: None,
        options: crate::protocol::CreationOptions {
            skip_setup: true,
            ..Default::default()
        },
    };
    let held = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&holder.id)),
            added,
            None,
            Caller::root(),
        )
        .await
        .unwrap()
        .workspace;
    fs::write(held.path.join("notes.txt"), "draft").unwrap();

    let preview = manager
        .preview_repository_removal((&repo.id).into(), None, false, Caller::root())
        .await
        .unwrap();

    assert!(preview.foreign_worktrees.is_empty(), "{preview:?}");
    assert!(preview.refusal.is_none(), "{preview:?}");
    let [listed] = preview.spaces.as_slice() else {
        panic!("{preview:?}");
    };
    assert_eq!(listed.space.id, holder.id);
    let [kept] = listed.held.as_slice() else {
        panic!("{preview:?}");
    };
    assert_eq!(kept.path, held.path);
    assert!(kept.work.is_some_and(|work| work.dirty), "{preview:?}");
}

#[tokio::test]
async fn a_preview_reports_the_refusal_of_worktrees_outside_shoal_unless_forced() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = (manager.repositories)
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let outside = repo.path.join(".claude/worktrees/agent");
    git(
        &repo.path,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "agent",
            outside.to_str().unwrap(),
        ],
    );
    let preview = async |force| {
        (manager.preview_repository_removal((&repo.id).into(), None, force, Caller::root()))
            .await
            .unwrap()
    };

    let refused = preview(false).await;
    let refusal = refused.refusal.unwrap();
    assert!(refusal.contains(outside.to_str().unwrap()), "{refusal}");
    let forced = preview(true).await;
    assert_eq!(forced.refusal, None);
    assert_eq!(
        forced.foreign_worktrees,
        [fs::canonicalize(&outside).unwrap()]
    );
}
