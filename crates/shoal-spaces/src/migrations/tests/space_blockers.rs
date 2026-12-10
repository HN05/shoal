//! The migrations that take space blockers off the forge.
use anyhow::Result;
use serde_json::{Value, json};
use shoal_store::Key;
use shoal_store::kinds::{kept_moved, put_moved};
use shoal_store::test_support::schemas::{migrate_to, samples::quiet_floor};

use crate::migrations::SCHEMA;

#[test]
fn the_queued_dependency_writes_and_removals_go() -> Result<()> {
    let mut db = quiet_floor(&SCHEMA)?;
    migrate_to(&mut db, &SCHEMA, 28)?;
    let (issue, blocker) = (
        "https://forge.example/o/r/issues/42",
        "https://forge.example/o/r/issues/12",
    );
    let key = Key::of(&[issue, blocker]);
    let pair = json!({"issue": issue, "blocker": blocker});
    put_moved(&db, "blocker_dependency_writes", &key, None, &pair)?;
    put_moved(&db, "blocker_dependency_removals", &key, None, &pair)?;
    assert_eq!(
        kept_moved::<Value>(&db, "blocker_dependency_writes")?.len(),
        1
    );

    migrate_to(&mut db, &SCHEMA, 29)?;

    for kind in ["blocker_dependency_writes", "blocker_dependency_removals"] {
        assert!(kept_moved::<Value>(&db, kind)?.is_empty(), "{kind}");
    }
    Ok(())
}

/// A space's progress record at migration 29 with `blockers`.
fn progress(space: &str, blockers: Value) -> Value {
    json!({"space_id": space, "blockers": blockers, "updated_at": 1})
}

fn section_on(issue: &str) -> Value {
    json!({"section": {"issue": issue, "state": "listed"}})
}

#[test]
fn each_item_a_space_blocker_s_line_shows_on_is_queued_for_a_rewrite() -> Result<()> {
    let mut db = quiet_floor(&SCHEMA)?;
    migrate_to(&mut db, &SCHEMA, 29)?;
    let repo = "https://forge.example/o/r";
    let (issue, pr) = (format!("{repo}/issues/42"), format!("{repo}/pulls/5"));
    let other = "https://forge.example/o/other/pulls/6";
    let blockers = json!([
        {"kind": "pr", "target": pr, "name": pr, "reason": "r", "recorded": section_on(&issue)},
        {"kind": "pr", "target": other, "name": other, "reason": "r", "recorded": section_on(&issue)},
        {"kind": "ci_run", "target": format!("{repo}/actions/runs/9"), "name": "n", "reason": "r",
            "recorded": section_on(&format!("{repo}/issues/43"))},
        {"kind": "issue", "target": format!("{repo}/issues/7"), "name": "n", "reason": "r",
            "recorded": {"dependency": {"issue": issue, "state": "written"}}},
        {"kind": "space", "target": "t", "name": "n", "reason": "r"},
    ]);
    put_moved(
        &db,
        "space_progress",
        &Key::new("space"),
        None,
        &progress("space", blockers),
    )?;

    migrate_to(&mut db, &SCHEMA, 30)?;

    let queued: Vec<(String, Value)> = (kept_moved::<Value>(&db, "blocker_section_items")?)
        .into_iter()
        .map(|(key, queued)| (key.as_str().to_owned(), queued))
        .collect();
    let item = |url: &str| (url.to_owned(), json!({"item": url, "pending": true}));
    assert_eq!(
        queued,
        [item(&issue), item(&format!("{repo}/issues/43")), item(&pr)]
    );
    Ok(())
}
