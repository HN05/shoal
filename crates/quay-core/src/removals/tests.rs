use std::path::Path;

use serde_json::{Value, json};
use shoal_protocol::{
    removal::{SpaceRemovalCheck, UnsavedWork},
    test_support,
};

use super::Removal;
use crate::fixtures::{REPOSITORY, workspace};

fn check(worktree: Value, rest: Value) -> SpaceRemovalCheck {
    let space = workspace("w1", 1, "fix", 0).space;
    let record = test_support::workspace("w1", REPOSITORY, "fix", Path::new("/work/fix"));
    let mut worktree_check = json!({
        "workspace": record, "running_commands": 0, "processes": [], "dirty": false,
        "unpushed_commits": 0, "branch": "fix", "head": "abc", "matches_default_branch": false,
    });
    merge(&mut worktree_check, worktree);
    let mut check = json!({"space": space, "worktree": worktree_check});
    merge(&mut check, rest);
    serde_json::from_value(check).unwrap()
}

fn merge(into: &mut Value, from: Value) {
    let Value::Object(from) = from else {
        panic!("expected an object: {from}");
    };
    into.as_object_mut().unwrap().extend(from);
}

#[test]
fn a_clean_workspace_loses_nothing_and_comes_back() {
    let removal = Removal::of(&check(json!({}), json!({})));

    assert_eq!(
        removal.losses,
        ["Stops its agent. `shoal restore` brings the thread back."]
    );
    assert_eq!(removal.changed_files, Vec::<String>::new());
    assert!(!removal.unsaved.deletes_unsaved(), "{:?}", removal.unsaved);
}

#[test]
fn unsaved_files_are_named_with_whether_a_restore_brings_them_back() {
    let files: Vec<String> = (1..=10).map(|file| format!("?? notes-{file}.md")).collect();
    let dirty = json!({
        "dirty": true, "unsaved_files_archived": true,
        "changed_files": files, "changed_files_omitted": 3,
    });

    let removal = Removal::of(&check(dirty, json!({})));

    assert_eq!(
        removal.losses[..2],
        [
            "Deletes uncommitted changes or untracked files.",
            "`shoal restore` brings them back until the checkpoint expires.",
        ]
    );
    assert_eq!(
        removal.changed_files.len(),
        9,
        "{:?}",
        removal.changed_files
    );
    assert_eq!(removal.changed_files[8], "… 5 more");
    assert!(
        matches!(
            removal.unsaved,
            UnsavedWork::Confirmed {
                files: true,
                files_restorable: true,
                ..
            }
        ),
        "{:?}",
        removal.unsaved
    );

    let unkept = json!({"dirty": true, "unsaved_files_archived": false});
    let removal = Removal::of(&check(unkept, json!({})));
    assert!(
        removal.losses[1].ends_with("so nothing restores them."),
        "{:?}",
        removal.losses
    );
}

#[test]
fn the_spaces_below_and_the_holds_are_named() {
    let rest = json!({
        "children": [{"id": "w2", "name": "docs"}, {"id": "w3", "name": "review"}],
        "disposable_children": ["w3"],
    });
    let mut held = check(json!({}), rest);
    held.space.holds = serde_json::from_value(json!([
        {"space_id": "w1", "name": "demo", "reason": "Friday", "created_at": 0},
    ]))
    .unwrap();

    let removal = Removal::of(&held);

    assert_eq!(
        removal.losses[..3],
        [
            "Removes the threads below it first, whatever their work or holds: docs.",
            "Removes the disposable threads below it, which keep no record to restore: review.",
            "Releases its holds: demo (Friday).",
        ]
    );
    assert_eq!(
        removal.unsaved.children(),
        Some(&["w2".into(), "w3".into()][..])
    );
}

#[test]
fn a_pooled_start_s_removal_confirms_no_space_below_it() {
    let removal = Removal::of_pooled("w1".into());

    assert!(removal.pooled);
    assert_eq!(removal.unsaved, UnsavedWork::taking(Vec::new()));
}

#[test]
fn a_disposable_space_names_only_what_counts() {
    let rest = json!({
        "children": [{"id": "w3", "name": "review"}],
        "disposable_children": ["w3"],
    });
    let mut disposable = check(json!({}), rest);
    disposable.space.disposable = true;

    let removal = Removal::of(&disposable);

    assert_eq!(
        removal.losses,
        ["Stops its agent. A disposable thread keeps no record to restore."]
    );
}
