use serde_json::json;

use super::*;

fn preview(spaces: serde_json::Value) -> RepositoryRemovalPreview {
    serde_json::from_value(json!({
        "repository": {
            "id": "r1", "path": "/shoal/app/.checkout", "source": "https://forge/app",
            "number": 1, "last_used": 0, "name": "app", "workspaces_dir": "/shoal/app",
        },
        "spaces": spaces,
    }))
    .unwrap()
}

#[test]
fn each_space_shows_the_work_its_removal_loses_on_its_machine() {
    let preview = preview(json!([
        {"id": "a", "name": "fix", "worktree": {}, "number": 3,
         "work": {"dirty": true, "unpushed_commits": 2}},
        {"id": "b", "name": "clean", "worktree": {}, "number": 4, "work": {}},
        {"id": "c", "name": "lost", "worktree": {}, "number": 5},
        {"id": "d", "name": "notes", "number": 6},
    ]));
    let block = block(&preview, Some("desk"));
    let lines: Vec<&str> = block.lines().collect();
    assert!(lines[0].ends_with("app on desk"), "{block}");
    assert!(
        lines[3].contains("3 fix: uncommitted files, 2 unpushed commits"),
        "{block}"
    );
    assert!(lines[4].trim_end().ends_with("4 clean"), "{block}");
    assert!(lines[5].contains("5 lost: work unknown"), "{block}");
    assert!(lines[6].trim_end().ends_with("6 notes"), "{block}");
}

#[test]
fn a_held_worktree_shows_under_its_holder_with_the_work_it_loses() {
    let preview = preview(json!([
        {"id": "a", "name": "fix", "worktree": {}, "number": 3, "work": {},
         "held": [
            {"path": "/shoal/app/second", "work": {"dirty": true}},
            {"path": "/shoal/app/third"},
         ]},
        {"id": "b", "name": "clean", "worktree": {}, "number": 4, "work": {}},
    ]));
    let block = block(&preview, None);
    let lines: Vec<&str> = block.lines().collect();
    assert!(lines[3].trim_end().ends_with("3 fix"), "{block}");
    assert!(
        lines[4].contains("holds /shoal/app/second: uncommitted files"),
        "{block}"
    );
    assert!(
        lines[5].contains("holds /shoal/app/third: work unknown"),
        "{block}"
    );
    assert!(lines[6].trim_end().ends_with("4 clean"), "{block}");
}

#[test]
fn worktrees_outside_shoal_follow_the_spaces() {
    let mut preview = preview(json!([{"id": "d", "name": "notes", "number": 6}]));
    preview.foreign_worktrees = vec![
        "/shoal/app/.checkout/.claude/worktrees/a".into(),
        "/elsewhere/b".into(),
    ];
    let listed = block(&preview, None);
    let lines: Vec<&str> = listed.lines().collect();
    assert!(lines[4].contains("--force deletes"), "{listed}");
    assert_eq!(
        lines[5..],
        [
            "  /shoal/app/.checkout/.claude/worktrees/a",
            "  /elsewhere/b"
        ],
        "{listed}"
    );
    preview.foreign_worktrees.clear();
    assert_eq!(block(&preview, None).lines().count(), 4);
}

#[test]
fn a_preview_that_reports_a_refusal_refuses_before_asking() {
    let mut preview = preview(json!([]));
    ensure_unrefused(&preview, None).unwrap();
    preview.refusal = Some("repository has worktrees outside Shoal".to_owned());
    let here = ensure_unrefused(&preview, None).unwrap_err().to_string();
    assert_eq!(here, "repository has worktrees outside Shoal");
    let elsewhere = ensure_unrefused(&preview, Some("desk"))
        .unwrap_err()
        .to_string();
    assert!(elsewhere.starts_with("on desk: "), "{elsewhere}");
}

#[test]
fn a_target_whose_spaces_cannot_be_read_names_its_checkout_and_why() {
    let local: crate::model::Repository = serde_json::from_value(json!({
        "id": "r1", "path": "/shoal/app/.checkout", "source": "https://forge/app",
        "number": 1, "last_used": 0, "name": "app", "workspaces_dir": "/shoal/app",
    }))
    .unwrap();
    let block = unread(&Target::Here(local), &anyhow::anyhow!("admin is propose"));
    assert!(block.contains("/shoal/app/.checkout"), "{block}");
    assert!(block.ends_with("admin is propose"), "{block}");
}
