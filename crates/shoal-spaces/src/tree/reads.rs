//! The reads of the space tree, over the store's one walk up and one walk
//! down.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_ids::space_ids::SpaceId;
use shoal_store::tree::{
    OwnAgents, Receiver, TrackedAgents, down, first_absent_above, has_agent, has_own_agent,
    parent_links, runs_agent, space_ref, up,
};

use crate::model::SpaceRef;

/// Each space a removal of another takes first, as `space_id, parent_id`:
/// the spaces below it, and the chats in a workspace's worktree, which are
/// not below it but cannot outlive it. Space 0 is never removed, so the
/// top-level spaces are taken first by none.
pub fn taken_first() -> String {
    format!(
        "(SELECT space_id,parent_id FROM {}
            UNION ALL SELECT id,within_id FROM spaces WHERE within_id IS NOT NULL)",
        parent_links()
    )
}

/// The recursive query `taken(id, depth)` of the space `?1` and each space
/// its removal takes before it. The parents a space may take keep it free
/// of cycles.
pub fn taken() -> String {
    format!(
        "WITH RECURSIVE taken(id, depth) AS (
            SELECT ?1, 0
            UNION ALL SELECT first.space_id, taken.depth + 1
                FROM taken JOIN {} AS first ON first.parent_id=taken.id
        )",
        taken_first()
    )
}

/// In any turn state.
pub fn agent_runs(db: &Connection, id: &SpaceId, agents: &TrackedAgents) -> Result<bool> {
    shoal_store::exists(
        db,
        &format!("SELECT 1 WHERE {}", runs_agent("?1")),
        params![id, agents.parameter()],
    )
}

/// Whether the space `id` has an agent of its own among `own`.
pub fn has_own(db: &Connection, id: &SpaceId, own: &OwnAgents) -> Result<bool> {
    shoal_store::exists(
        db,
        &format!("SELECT 1 WHERE {}", has_own_agent("?1")),
        params![id, own.parameter()],
    )
}

/// None for a top-level space.
pub fn parent_id(db: &Connection, id: &SpaceId) -> Result<Option<SpaceId>> {
    Ok(db
        .prepare_cached(&format!(
            "SELECT parent_id FROM {} WHERE space_id=?1",
            parent_links()
        ))?
        .query_row([id], |row| row.get(0))
        .optional()?)
}

/// By the ID of the space below, which a top-level space is not. The parent
/// may run on another machine.
pub fn parent_ids(db: &Connection) -> Result<HashMap<SpaceId, SpaceId>> {
    Ok(db
        .prepare(&format!(
            "SELECT space_id, parent_id FROM {}",
            parent_links()
        ))?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Each with that parent, which runs on another machine.
pub fn below_elsewhere(db: &Connection) -> Result<Vec<(SpaceId, SpaceId)>> {
    Ok(db
        .prepare(
            "SELECT space_id, parent_id FROM space_parents
                WHERE NOT EXISTS (SELECT 1 FROM spaces WHERE spaces.id=space_parents.parent_id)",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// By the space above them there: each space without an agent of its own
/// whose parent runs elsewhere, then those below it whose activity it would
/// receive, as [`delegated`] walks them.
pub fn delegated_elsewhere(
    db: &Connection,
    own: &OwnAgents,
) -> Result<Vec<(SpaceId, Vec<SpaceRef>)>> {
    let mut groups = Vec::new();
    for (space, above) in below_elsewhere(db)? {
        if has_own(db, &space, own)? {
            continue;
        }
        let Some(first) = space_ref_of(db, &space)? else {
            continue;
        };
        let spaces = [first].into_iter().chain(delegated(db, &space, own)?);
        groups.push((above, spaces.collect()));
    }
    Ok(groups)
}

fn space_ref_of(db: &Connection, id: &SpaceId) -> Result<Option<SpaceRef>> {
    Ok(db
        .query_row(
            "SELECT spaces.id,spaces.name,workspaces.id IS NOT NULL,workspaces.branch
                FROM spaces
                LEFT JOIN workspaces ON workspaces.id=spaces.id WHERE spaces.id=?1",
            [id],
            space_ref,
        )
        .optional()?)
}

/// As [`has_agent`] counts one.
pub fn with_agents(db: &Connection, agents: &TrackedAgents) -> Result<HashSet<SpaceId>> {
    Ok(db
        .prepare(&format!(
            "SELECT id FROM spaces WHERE {}",
            has_agent("spaces.id")
        ))?
        .query_map(params![Option::<String>::None, agents.parameter()], |row| {
            row.get(0)
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// A query of `columns` from the workspace whose ID is parameter 1 and the
/// workspaces below it, through spaces of either kind, or from every
/// workspace when the parameter is NULL, by name.
pub fn subtree_query(columns: &str) -> String {
    format!(
        "{} SELECT {columns} FROM spaces JOIN workspaces USING(id)
            WHERE ?1 IS NULL OR id IN (SELECT id FROM down) ORDER BY name",
        down("true")
    )
}

/// By name.
pub fn children(db: &Connection, id: &SpaceId) -> Result<Vec<SpaceRef>> {
    Ok(db
        .prepare_cached(
            "SELECT spaces.id,spaces.name,workspaces.id IS NOT NULL,workspaces.branch
                FROM space_parents
                JOIN spaces ON spaces.id=space_parents.space_id
                LEFT JOIN workspaces ON workspaces.id=spaces.id
                WHERE space_parents.parent_id=?1 ORDER BY spaces.name",
        )?
        .query_map([id], space_ref)?
        .collect::<rusqlite::Result<_>>()?)
}

/// None for a top-level space.
pub fn parent(db: &Connection, id: &SpaceId) -> Result<Option<SpaceRef>> {
    Ok(db
        .prepare_cached(&format!(
            "SELECT spaces.id,spaces.name,workspaces.id IS NOT NULL,workspaces.branch
                FROM {} AS link
                JOIN spaces ON spaces.id=link.parent_id
                LEFT JOIN workspaces ON workspaces.id=spaces.id
                WHERE link.space_id=?1",
            parent_links()
        ))?
        .query_row([id], space_ref)
        .optional()?)
}

pub fn delegated(db: &Connection, id: &SpaceId, own: &OwnAgents) -> Result<Vec<SpaceRef>> {
    Ok(db
        .prepare(&format!(
            "{} SELECT spaces.id,spaces.name,workspaces.id IS NOT NULL,workspaces.branch
                FROM down
                JOIN spaces USING(id) LEFT JOIN workspaces ON workspaces.id=spaces.id
                WHERE depth > 0 ORDER BY depth, name",
            down(&format!("NOT {}", has_own_agent("space_parents.space_id")))
        ))?
        .query_map(params![id, own.parameter()], space_ref)?
        .collect::<rusqlite::Result<_>>()?)
}

/// Each as the path of spaces down to it from the topmost space that
/// receives `id`'s own activity: `id` itself when it has an agent of its
/// own, otherwise the nearest ancestor that has one, or the root.
pub fn receiving_paths(
    db: &Connection,
    id: &SpaceId,
    own: &OwnAgents,
) -> Result<Vec<Vec<SpaceId>>> {
    let receivers = receiving_ancestors(db, id, own)?;
    Ok(delegation_paths(db, id, own)?
        .into_iter()
        .map(|path| receivers.iter().cloned().chain(path).collect())
        .collect())
}

/// Topmost first: each parent while the space below it has no agent of its
/// own.
fn receiving_ancestors(db: &Connection, id: &SpaceId, own: &OwnAgents) -> Result<Vec<SpaceId>> {
    Ok(db
        .prepare(&format!(
            "{} SELECT id FROM up WHERE depth > 0 ORDER BY depth DESC",
            up(&format!("NOT {}", has_own_agent("up.id")))
        ))?
        .query_map(params![id, own.parameter()], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Each as the path of spaces from `id` down to it.
fn delegation_paths(db: &Connection, id: &SpaceId, own: &OwnAgents) -> Result<Vec<Vec<SpaceId>>> {
    db.prepare(&format!(
        "{} SELECT path FROM down ORDER BY depth, id",
        down(&format!("NOT {}", has_own_agent("space_parents.space_id")))
    ))?
    .query_map(params![id, own.parameter()], |row| row.get::<_, String>(0))?
    .map(|path| {
        Ok(path?
            .split(',')
            .map(|id| SpaceId::from(id.to_owned()))
            .collect())
    })
    .collect()
}

/// The longest chain of spaces whose removals take the space first, each
/// the next one's, as [`taken_first`] links them.
pub fn removal_depth(db: &Connection, id: &SpaceId) -> Result<u32> {
    let sql = format!(
        "WITH RECURSIVE taking(id, depth) AS (
            SELECT ?1, 0
            UNION ALL SELECT first.parent_id, taking.depth + 1
                FROM taking JOIN {} AS first ON first.space_id=taking.id
        ) SELECT MAX(depth) FROM taking",
        taken_first()
    );
    Ok(db.query_row(&sql, [id], |row| row.get(0))?)
}

/// The nearest space from `id` up with an agent, or the first one above on
/// another machine.
pub fn receiver_from(
    db: &Connection,
    id: &SpaceId,
    agents: &TrackedAgents,
) -> Result<Option<Receiver>> {
    let here = db
        .query_row(
            &format!(
                "{} SELECT id FROM up WHERE {} ORDER BY depth LIMIT 1",
                up("true"),
                has_agent("up.id")
            ),
            params![id, agents.parameter()],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(here) = here {
        return Ok(Some(Receiver::Here(here)));
    }
    Ok(first_absent_above(db, id)?.map(Receiver::Elsewhere))
}
