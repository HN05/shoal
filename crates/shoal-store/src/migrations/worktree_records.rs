//! The Rust of the migrations that name worktrees in records. Migration 480
//! makes each workspace's record its worktree's own: the worktree takes its
//! space's repository, and the space names the worktree its agent works in,
//! which keeps the space's ID as its own. Migration 492 names in each
//! execution the worktree it runs in.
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

/// Name in each execution's record the worktree it runs in: the one its
/// space works in, which every execution ran in until an execution could
/// run in a worktree its space reaches through its access. A chat's
/// executions name none.
pub(super) fn name_execution_worktrees(db: &Connection) -> Result<()> {
    let spaces: BTreeMap<Key, Map<String, Value>> = kept_moved::<Map<String, Value>>(db, "spaces")?
        .into_iter()
        .collect();
    for (key, mut execution) in kept_moved::<Map<String, Value>>(db, "executions")? {
        let space = (execution.get("space_id").and_then(Value::as_str))
            .with_context(|| format!("execution {key} names no space"))?
            .to_owned();
        let worktree = (spaces.get(&Key::new(space.as_str())))
            .and_then(|record| record.get("worktree"))
            .filter(|worktree| !worktree.is_null())
            .cloned();
        let Some(worktree) = worktree else {
            continue;
        };
        execution.insert("worktree_id".into(), worktree);
        put_moved(
            db,
            "executions",
            &key,
            Some(&SpaceId::from(space)),
            &execution,
        )?;
    }
    Ok(())
}
