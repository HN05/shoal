use super::*;
use crate::model::{RefWorktree, SpaceRef};

/// A reference to the workspace or chat `id`.
fn reference(id: &str, worktree: bool) -> SpaceRef {
    SpaceRef {
        id: id.into(),
        name: id.into(),
        worktree: worktree.then_some(RefWorktree { branch: None }),
    }
}

/// The chat `id`, below the workspace `parent` when given, whose agent is
/// Claude.
fn chat(id: &str, parent: Option<&str>) -> Space {
    let chat: Space = serde_json::from_value(serde_json::json!({
        "id": id, "repository_id": "repo", "name": id, "agent": "claude",
        "started_at": 0, "session": "session",
        "parent": parent.map(|parent| reference(parent, true)),
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "workdir": {"kind": "checkout", "path": "/repo"},
    }))
    .unwrap();
    chat
}

/// The workspace `id`, below the workspace `parent` when given.
fn workspace(id: &str, parent: Option<&str>) -> Space {
    let mut workspace = crate::model::Workspace::new_record(
        "repo".into(),
        id.into(),
        format!("/work/{id}").into(),
        crate::model::Head::Branch(id.into()),
        crate::state::WorkspaceState::Ready,
    );
    workspace.id = id.into();
    workspace.parent = parent.map(|parent| reference(parent, true));
    workspace.into()
}

fn ids(spaces: &[Space]) -> Vec<&str> {
    spaces.iter().map(|space| space.id.as_str()).collect()
}

/// A tree of spaces: `split` and the chat `talk` below `worker`,
/// `nested` below `split`, and `other` on its own.
fn tree() -> Spaces {
    Spaces(vec![
        workspace("worker", None),
        workspace("split", Some("worker")),
        workspace("nested", Some("split")),
        chat("talk", Some("worker")),
        workspace("other", None),
    ])
}

#[test]
fn a_batch_writes_a_file_for_each_space_no_other_selected_space_carries() {
    let tree = tree();
    let find = |id: &str| tree.iter().find(|space| space.id == id).unwrap().clone();
    let batch = [find("nested"), find("worker"), find("other")];

    let alone = exported_alone(&batch, &tree, &Carrying::Subtree);
    assert_eq!(ids(&alone), ["worker", "other"]);

    // Without the spaces below, only a selected one goes in its parent's
    // file, and one below a space that stays goes in a file of its own.
    let selected = Carrying::Selected(vec!["nested".into(), "split".into()]);
    let batch = [find("worker"), find("split"), find("nested")];
    assert_eq!(ids(&exported_alone(&batch, &tree, &selected)), ["worker"]);
    let selected = Carrying::Selected(vec!["worker".into(), "nested".into()]);
    let batch = [find("worker"), find("nested")];
    assert_eq!(
        ids(&exported_alone(&batch, &tree, &selected)),
        ["worker", "nested"]
    );
}

#[tokio::test]
async fn a_disposable_chat_is_refused() {
    let temp = tempfile::tempdir().unwrap();
    let paths = CommandPaths::new(crate::paths::Paths::for_test(temp.path()), None);
    let mut scratch = chat("scratch", None);
    scratch.disposable = true;
    let spaces = Spaces(vec![scratch.clone()]);

    let refused = check_export(&paths, scratch, None, &spaces, &Carrying::Subtree).await;

    let refused = format!("{:#}", refused.err().unwrap());
    assert!(refused.contains("disposable"), "{refused}");
}

#[tokio::test]
async fn a_disposable_chat_below_the_moved_one_is_refused() {
    let temp = tempfile::tempdir().unwrap();
    let paths = CommandPaths::new(crate::paths::Paths::for_test(temp.path()), None);
    let (top, mut scratch) = (chat("top", None), chat("scratch", None));
    scratch.parent = Some(reference("top", false));
    scratch.disposable = true;
    let spaces = Spaces(vec![top.clone(), scratch]);

    let refused = check_export(&paths, top, None, &spaces, &Carrying::Subtree).await;

    let refused = format!("{:#}", refused.err().unwrap());
    assert!(
        refused.contains("scratch: space scratch is disposable"),
        "{refused}"
    );
}

/// The removal check of `space`, whose worktree has unsaved files that a
/// checkpoint keeps, with the spaces `children` below it.
fn removal_check(space: &Space, children: &[&str]) -> SpaceRemovalCheck {
    let workspace = space.to_workspace().unwrap();
    let worktree = serde_json::json!({
        "workspace": workspace, "running_commands": 0, "processes": [], "dirty": true,
        "unsaved_files_archived": true, "unpushed_commits": 0, "branch": "worker",
        "matches_default_branch": true,
    });
    let children: Vec<SpaceRef> = (children.iter()).map(|id| reference(id, true)).collect();
    serde_json::from_value(serde_json::json!({
        "space": space, "worktree": worktree, "children": children,
    }))
    .unwrap()
}

#[test]
fn a_moved_workspace_consents_to_its_files_and_only_the_spaces_it_carries() {
    let tree = tree();
    let worker = tree.iter().find(|space| space.id == "worker").unwrap();
    let carried = carried_spaces(&tree, &worker.id, &Carrying::Selected(vec!["split".into()]));
    let checked = Checked {
        check: removal_check(worker, &["nested", "split", "talk"]),
        carried,
    };

    assert_eq!(
        checked.unsaved(),
        UnsavedWork::Confirmed {
            files: true,
            detached_head: None,
            files_restorable: true,
            children: Some(vec!["split".into()]),
        }
    );
}
