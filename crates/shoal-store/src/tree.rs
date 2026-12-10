//! The walks of the tree of spaces in `space_parents`, and the reads of it
//! that more than one subsystem shares. Every subsystem that follows the
//! tree builds its queries on these walks.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{RefWorktree, SpaceRef};

use crate::among::Among;
use crate::{Read, State};

/// The workspaces whose agent the daemon tracks. An agent counts whether it
/// reports turn states from hooks or not, as custom and Happy agents do not.
#[derive(Debug, Clone, Default)]
pub struct TrackedAgents(Vec<SpaceId>);

impl TrackedAgents {
    pub fn of(agents: &[SpaceId]) -> Self {
        Self(agents.to_vec())
    }

    /// These agents and those whose agent reports its turn state in
    /// `state`, which [`has_agent`] counts.
    pub fn with_reporting(&self, state: &State) -> AgentSpaces {
        let mut agents = self.0.clone();
        agents.extend(crate::agent_states::reporting_spaces(state));
        AgentSpaces(agents)
    }

    /// The JSON array of IDs that [`runs_agent`] reads as `?2`.
    pub fn parameter(&self) -> String {
        ids_parameter(&self.0)
    }
}

/// The spaces with an agent that runs or reports its turn state, which
/// [`TrackedAgents::with_reporting`] alone makes.
#[derive(Debug, Clone)]
pub struct AgentSpaces(Vec<SpaceId>);

impl AgentSpaces {
    /// The JSON array of IDs that [`has_agent`] reads as `?2`.
    pub fn parameter(&self) -> String {
        ids_parameter(&self.0)
    }
}

fn ids_parameter(ids: &[SpaceId]) -> String {
    serde_json::Value::from(ids.iter().map(SpaceId::as_str).collect::<Vec<_>>()).to_string()
}

/// The spaces with an agent of their own: one that runs, is recorded, is
/// queued to start or restore, or is saved for `shoal resume`. A space whose
/// agent was discarded has none. See `docs/design/spaces.md`.
#[derive(Debug, Clone, Default)]
pub struct OwnAgents {
    running: HashSet<SpaceId>,
    waiting: HashSet<SpaceId>,
}

impl OwnAgents {
    /// The spaces whose agents run, and those whose agent waits to run
    /// again.
    pub fn new(
        running: impl IntoIterator<Item = SpaceId>,
        waiting: impl IntoIterator<Item = SpaceId>,
    ) -> Self {
        Self {
            running: running.into_iter().collect(),
            waiting: waiting.into_iter().collect(),
        }
    }

    /// Whether the agent of the space `id` runs.
    pub fn runs(&self, id: &SpaceId) -> bool {
        self.running.contains(id)
    }

    /// Whether the space `id` has an agent of its own.
    pub fn has(&self, id: &SpaceId) -> bool {
        self.runs(id) || self.waiting.contains(id)
    }

    /// The JSON array of IDs that [`has_own_agent`] reads as `?2`.
    pub fn parameter(&self) -> String {
        let ids = self.running.union(&self.waiting).map(SpaceId::as_str);
        serde_json::Value::from(ids.collect::<Vec<_>>()).to_string()
    }
}

/// The parent links that lead to a space, as `space_id, parent_id`: each
/// but those of the top-level spaces, whose parent is space 0. Space 0
/// stands for the user, whom callers still name as no party, so every read
/// of a space's parent takes these links.
pub fn parent_links() -> String {
    format!(
        "(SELECT space_id,parent_id FROM space_parents WHERE parent_id<>'{}')",
        SpaceId::ROOT
    )
}

/// The one walk up: a recursive query `up(id, depth)` of the space `?1` at
/// depth 0 and the spaces above it, nearest first, going on above a space
/// only while `climb`, an SQL condition on `up.id`, holds. It ends below
/// space 0, as [`parent_links`] says.
pub fn up(climb: &str) -> String {
    walk_up(&parent_links(), climb)
}

/// [`up`] from each of the spaces an [`Among`] binds as `?1`: a recursive
/// query `up(space, id, depth)` of each `space` at depth 0 and the spaces
/// above it.
pub fn up_from_each() -> String {
    format!(
        "WITH RECURSIVE up(space, id, depth) AS (
            SELECT value, value, 0 FROM json_each(?1)
            UNION ALL SELECT up.space, link.parent_id, up.depth + 1 FROM up
                JOIN {} AS link ON link.space_id=up.id
        )",
        parent_links()
    )
}

/// The walk up of a party: [`up`], going on to space 0, which ends every
/// walk for a party above.
pub fn up_to_root(climb: &str) -> String {
    walk_up("space_parents", climb)
}

/// The walk up over `links`, a table or query of `space_id, parent_id`.
fn walk_up(links: &str, climb: &str) -> String {
    format!(
        "WITH RECURSIVE up(id, depth) AS (
            SELECT ?1, 0
            UNION ALL SELECT link.parent_id, up.depth + 1 FROM up
                JOIN {links} AS link ON link.space_id=up.id
                WHERE {climb}
        )"
    )
}

/// The one walk down: a recursive query `down(id, depth, path)` of the
/// space `?1` at depth 0 and the spaces below it, each with the IDs from
/// `?1` down to it joined by commas, entering a space below only while
/// `descend`, an SQL condition on its `space_parents.space_id`, holds.
pub fn down(descend: &str) -> String {
    format!(
        "WITH RECURSIVE down(id, depth, path) AS (
            SELECT ?1, 0, ?1
            UNION ALL SELECT space_parents.space_id, down.depth + 1,
                    down.path || ',' || space_parents.space_id
                FROM down JOIN space_parents ON space_parents.parent_id=down.id
                WHERE {descend}
        )"
    )
}

/// SQL true when the space in `column` has an agent: one among the
/// [`AgentSpaces`] bound as `?2`, or a queued restore, whose agent receives
/// what arrived once it starts.
pub fn has_agent(column: &str) -> String {
    format!(
        "({} OR EXISTS (SELECT 1 FROM agent_queue
                WHERE agent_queue.space_id={column} AND agent_queue.kind='{}'))",
        runs_agent(column),
        shoal_protocol::state::QueueKind::Restore,
    )
}

/// SQL true when the agent of the space in `column` runs: one among the
/// tracked agents bound as parameter `?2`.
pub fn runs_agent(column: &str) -> String {
    among_agents(column)
}

/// SQL true when the space in `column` has an agent of its own: one among
/// the [`OwnAgents`] bound as parameter `?2`.
pub fn has_own_agent(column: &str) -> String {
    among_agents(column)
}

/// SQL true when the space in `column` is among the spaces bound as
/// parameter `?2`.
fn among_agents(column: &str) -> String {
    format!("({column} IN (SELECT value FROM json_each(?2)))")
}

/// The first space above the space `id` that this machine does not have,
/// as when its parent runs on another joined machine. Every machine has
/// space 0, so this is never space 0.
pub fn first_absent_above(db: &Connection, id: &SpaceId) -> Result<Option<SpaceId>> {
    Ok(db
        .query_row(
            &format!(
                "{} SELECT id FROM up WHERE depth > 0
                    AND NOT EXISTS (SELECT 1 FROM spaces WHERE spaces.id=up.id)
                    ORDER BY depth LIMIT 1",
                up("true")
            ),
            [id],
            |row| row.get(0),
        )
        .optional()?)
}

/// `id` and every space below it, `id` first.
pub fn subtree(db: &Connection, id: &SpaceId) -> Result<Vec<SpaceId>> {
    Ok(db
        .prepare(&format!(
            "{} SELECT id FROM down ORDER BY depth, id",
            down("true")
        ))?
        .query_map([id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The spaces above the space `id` that have an agent, nearest first.
pub fn spaces_above(db: &Read<'_>, id: &SpaceId, agents: &TrackedAgents) -> Result<Vec<SpaceId>> {
    let agents = agents.with_reporting(db.state());
    Ok(db
        .prepare(&format!(
            "{} SELECT id FROM up WHERE depth > 0 AND {} ORDER BY depth",
            up("true"),
            has_agent("up.id")
        ))?
        .query_map(params![id, agents.parameter()], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Where an event a space passes up goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Receiver {
    /// To this machine's party: a space's agent, or space 0, which stands
    /// for the user.
    Here(SpaceId),
    /// To the machine of the space, the first above that this machine has
    /// not, where the tree goes on.
    Elsewhere(SpaceId),
}

/// Where what the space `id` sends up goes: to the nearest party above it
/// that takes it, a space with an agent or else space 0, or to the first
/// space above that this machine has not, where the tree goes on first.
pub fn receiver_above(db: &Read<'_>, id: &SpaceId, agents: &TrackedAgents) -> Result<Receiver> {
    receiver(db, id, agents, 1)
}

/// [`receiver_above`], counting the space `id` itself, one of this
/// machine's, as the nearest party.
pub fn receiver_from(db: &Read<'_>, id: &SpaceId, agents: &TrackedAgents) -> Result<Receiver> {
    receiver(db, id, agents, 0)
}

/// The receiver from the space `id` up, from the depth `from`. A space this
/// machine no longer has leads nowhere but to space 0.
fn receiver(db: &Read<'_>, id: &SpaceId, agents: &TrackedAgents, from: u32) -> Result<Receiver> {
    let agents = agents.with_reporting(db.state());
    let found = db
        .query_row(
            &format!(
                "{} SELECT up.id, spaces.id IS NOT NULL FROM up LEFT JOIN spaces USING(id)
                    WHERE depth >= ?3 AND (up.id='{}' OR {} OR (depth > 0 AND spaces.id IS NULL))
                    ORDER BY depth LIMIT 1",
                up_to_root("true"),
                SpaceId::ROOT,
                has_agent("up.id")
            ),
            params![id, agents.parameter(), from],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(match found {
        Some((id, true)) => Receiver::Here(id),
        Some((id, false)) => Receiver::Elsewhere(id),
        None => Receiver::Here(SpaceId::root()),
    })
}

/// The space `id` as a record names another space; none once it is gone.
pub fn space_ref_of(db: &Connection, id: &SpaceId) -> Result<Option<SpaceRef>> {
    Ok(db
        .query_row(
            &format!(
                "SELECT {SPACE_REF_COLUMNS} FROM spaces LEFT JOIN workspaces USING(id)
                    WHERE spaces.id=?1"
            ),
            [id],
            space_ref,
        )
        .optional()?)
}

/// What [`space_ref`] reads, from `spaces` with `workspaces` left joined.
pub const SPACE_REF_COLUMNS: &str =
    "spaces.id,spaces.record AS space_record,workspaces.id IS NOT NULL,workspaces.branch";

/// A space's ID, name, whether it has a worktree and its branch, as the
/// first four columns hold them.
pub fn space_ref(row: &rusqlite::Row<'_>) -> rusqlite::Result<SpaceRef> {
    Ok(SpaceRef {
        id: row.get(0)?,
        name: crate::space_records::name(row, "space_record")?,
        worktree: match row.get(2)? {
            true => Some(RefWorktree {
                branch: row.get(3)?,
            }),
            false => None,
        },
    })
}

/// The spaces above the space `id`, nearest first.
pub fn ancestors(db: &Connection, id: &SpaceId) -> Result<Vec<SpaceRef>> {
    let mut ancestors = ancestors_among(db, &Among::new([id]))?;
    Ok(ancestors.remove(id).unwrap_or_default())
}

/// The spaces above each space `among` covers, nearest first, as
/// [`ancestors`] lists them; none for a space without any.
pub fn ancestors_among(db: &Connection, among: &Among) -> Result<HashMap<SpaceId, Vec<SpaceRef>>> {
    let mut statement = db.prepare_cached(&format!(
        "{} SELECT {SPACE_REF_COLUMNS}, up.space FROM up
            JOIN spaces USING(id) LEFT JOIN workspaces ON workspaces.id=spaces.id
            WHERE depth > 0 ORDER BY up.space, depth",
        up_from_each()
    ))?;
    let rows = statement.query_map([among], |row| {
        Ok((row.get::<_, SpaceId>(4)?, space_ref(row)?))
    })?;
    let mut ancestors: HashMap<SpaceId, Vec<SpaceRef>> = HashMap::new();
    for row in rows {
        let (space, ancestor) = row?;
        ancestors.entry(space).or_default().push(ancestor);
    }
    Ok(ancestors)
}

#[cfg(test)]
mod tests;
