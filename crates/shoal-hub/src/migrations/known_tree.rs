//! The preparation of migration 23. Each space of the known tree names the
//! worktree it has as a `worktree` object instead of a `kind` beside its
//! branch.
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value};

pub(super) fn nest_worktrees(db: &Connection) -> Result<()> {
    let tree: Option<String> = db
        .query_row("SELECT tree FROM hub_known_tree WHERE id=1", [], |row| {
            row.get(0)
        })
        .optional()?;
    let Some(tree) = tree else {
        return Ok(());
    };
    let mut tree: Value = serde_json::from_str(&tree).context("the known tree")?;
    nest_spaces(&mut tree);
    db.execute(
        "UPDATE hub_known_tree SET tree=?1 WHERE id=1",
        params![tree.to_string()],
    )?;
    Ok(())
}

/// Nest the worktree of each space of the known `tree`.
fn nest_spaces(tree: &mut Value) {
    let spaces = (tree.get_mut("spaces").and_then(Value::as_array_mut))
        .into_iter()
        .flatten();
    for space in spaces.filter_map(Value::as_object_mut) {
        nest(space);
    }
}

/// Move the branch of a space with a worktree under `worktree`, dropping
/// `kind`.
fn nest(space: &mut Map<String, Value>) {
    if space.remove("kind").is_some_and(|kind| kind == "workspace") {
        let mut worktree = Map::new();
        if let Some(branch) = space.remove("branch").filter(|branch| !branch.is_null()) {
            worktree.insert("branch".into(), branch);
        }
        space.insert("worktree".into(), Value::Object(worktree));
    }
}
