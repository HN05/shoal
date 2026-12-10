//! The Rust of the migrations that take space blockers off the forge.
use std::collections::BTreeSet;

use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Value, json};
use shoal_forge_types::items::reference::ItemRef;
use shoal_store::Key;
use shoal_store::kinds::{kept_moved, put_moved, remove_moved};

/// The kinds that kept the dependency writes and removals of space
/// blockers.
const DEPENDENCY_KINDS: [&str; 2] = ["blocker_dependency_writes", "blocker_dependency_removals"];

/// Remove every record of the dependency writes and removals Shoal had
/// queued for space blockers.
pub(super) fn forget_dependency_writes(db: &Connection) -> Result<()> {
    for kind in DEPENDENCY_KINDS {
        for (key, _) in kept_moved::<Value>(db, kind)? {
            remove_moved(db, kind, &key, None)?;
        }
    }
    Ok(())
}

/// Queue for a rewrite each issue whose "Blocked by" section lists a space
/// blocker's line, and each item of its repository whose "Blocks" section
/// names the issue for one, so their next write leaves those lines out.
pub(super) fn rewrite_space_blocker_sections(db: &Connection) -> Result<()> {
    let mut items = BTreeSet::new();
    for (_, progress) in kept_moved::<Value>(db, "space_progress")? {
        let blockers = progress.get("blockers").and_then(Value::as_array);
        items.extend(blockers.into_iter().flatten().flat_map(section_items));
    }
    for item in items {
        let queued = json!({"item": item, "pending": true});
        put_moved(
            db,
            "blocker_section_items",
            &Key::new(item.as_str()),
            None,
            &queued,
        )?;
    }
    Ok(())
}

/// The URLs of the items whose sections show the line of `blocker`: the
/// issue whose section lists it, and the item it names when that is of the
/// issue's repository. None for a blocker no section lists.
fn section_items(blocker: &Value) -> Vec<String> {
    let issue = (blocker.pointer("/recorded/section/issue"))
        .and_then(Value::as_str)
        .and_then(|url| url.parse::<ItemRef>().ok());
    let Some(issue) = issue else {
        return Vec::new();
    };
    let named = (blocker.get("target"))
        .and_then(Value::as_str)
        .and_then(|url| url.parse::<ItemRef>().ok())
        .filter(|item| item.kind().item().is_some())
        .filter(|item| item.belongs_to(issue.repository()).is_ok());
    let mut items = vec![issue.url().to_owned()];
    items.extend(named.map(|item| item.url().to_owned()));
    items
}
