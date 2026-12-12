//! The Rust of migration 480, which makes each workspace's record its
//! worktree's own: the worktree takes its space's repository, and the space
//! names the worktree its agent works in, which keeps the space's ID as its
//! own.
use std::collections::BTreeMap;

use anyhow::{Context, Result};
use rusqlite::Connection;
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;

use crate::Key;
use crate::kinds::{kept_moved, put_moved};

/// Name each worktree in its space's record, and give the worktree its
/// space's repository.
pub(super) fn name_worktrees(db: &Connection) -> Result<()> {
    let spaces: BTreeMap<Key, Map<String, Value>> = kept_moved::<Map<String, Value>>(db, "spaces")?
        .into_iter()
        .collect();
    for (key, mut worktree) in kept_moved::<Map<String, Value>>(db, "workspaces")? {
        let mut space =
            (spaces.get(&key).cloned()).with_context(|| format!("worktree {key} has no space"))?;
        let repository = (space.get("repository_id").cloned())
            .with_context(|| format!("worktree {key} has no repository"))?;
        worktree.insert("repository_id".into(), repository);
        put_moved(db, "workspaces", &key, None, &worktree)?;
        space.insert("worktree".into(), Value::from(key.as_str()));
        let id = SpaceId::from(key.as_str().to_owned());
        put_moved(db, "spaces", &key, Some(&id), &space)?;
    }
    Ok(())
}
