//! The walks of the tree of spaces that the parent links make, and the reads of it
//! that more than one subsystem shares. Every subsystem that follows the
//! tree builds its queries on these walks.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{RefWorktree, SpaceRef};

use crate::workspace_records::StoredHead;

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
    /// Whether the space `id` has an agent, as [`has_agent`] counts one.
    pub fn has(&self, db: &Connection, id: &SpaceId) -> Result<bool> {
        crate::exists(
            db,
            &format!("SELECT 1 WHERE {}", has_agent("?1")),
            params![id, self.parameter()],
        )
    }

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

/// The spaces above the space `id`, nearest first, up to the top-level
/// one. A link that leads back into the line ends the walk.
pub fn above(state: &State, id: &SpaceId) -> Vec<SpaceId> {
    line_above(id, |at| crate::parent_records::parent_id(state, at))
}

/// The path from the space `id` down to each space below it, `id`'s own
/// first, nearest first and those of one depth by ID. The walk enters a
/// space only while `enter` holds for it.
pub fn below(
    state: &State,
    id: &SpaceId,
    enter: impl FnMut(&SpaceId) -> bool,
) -> Vec<Vec<SpaceId>> {
    let top_level = match id.is_root() {
        true => top_level(state),
        false => Vec::new(),
    };
    let children_of = |at: &SpaceId| match at.is_root() {
        true => top_level.clone(),
        false => linked_below(state, at),
    };
    paths_below(id, children_of, enter)
}

/// The spaces right below the space `id`: for space 0, the top-level
/// spaces.
pub fn children(state: &State, id: &SpaceId) -> Vec<SpaceId> {
    match id.is_root() {
        true => top_level(state),
        false => linked_below(state, id),
    }
}

/// The spaces whose links name `parent`.
fn linked_below(state: &State, parent: &SpaceId) -> Vec<SpaceId> {
    (crate::parent_records::children(state, parent))
        .map(|link| link.space_id.clone())
        .collect()
}

/// The spaces below space 0: every other space without a link to a
/// parent.
fn top_level(state: &State) -> Vec<SpaceId> {
    (crate::spaces::ids(state).into_iter())
        .filter(|id| !id.is_root() && crate::parent_records::link(state, id).is_none())
        .collect()
}

/// [`above`] over the links `parent_of` reads.
fn line_above(id: &SpaceId, parent_of: impl Fn(&SpaceId) -> Option<SpaceId>) -> Vec<SpaceId> {
    let mut line: Vec<SpaceId> = Vec::new();
    let mut at = id.clone();
    while let Some(parent) = parent_of(&at) {
        if parent == *id || line.contains(&parent) {
            break;
        }
        line.push(parent.clone());
        at = parent;
    }
    line
}

/// [`below`] over the links `children_of` reads.
fn paths_below(
    id: &SpaceId,
    children_of: impl Fn(&SpaceId) -> Vec<SpaceId>,
    mut enter: impl FnMut(&SpaceId) -> bool,
) -> Vec<Vec<SpaceId>> {
    let mut paths = vec![vec![id.clone()]];
    let mut level = 0;
    while level < paths.len() {
        let end = paths.len();
        let mut next: Vec<Vec<SpaceId>> = Vec::new();
        for path in &paths[level..end] {
            let at = path.last().expect("a path holds its space");
            for child in children_of(at) {
                if path.contains(&child) || !enter(&child) {
                    continue;
                }
                let mut deeper = path.clone();
                deeper.push(child);
                next.push(deeper);
            }
        }
        next.sort_by(|a, b| a.last().cmp(&b.last()));
        paths.extend(next);
        level = end;
    }
    paths
}

/// `id` and every space below it, `id` first.
pub fn subtree(state: &State, id: &SpaceId) -> Vec<SpaceId> {
    (below(state, id, |_| true).into_iter())
        .filter_map(|mut path| path.pop())
        .collect()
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
pub fn first_absent_above(state: &State, id: &SpaceId) -> Option<SpaceId> {
    (above(state, id).into_iter()).find(|space| !crate::spaces::exists(state, space))
}

/// The spaces above the space `id` that have an agent, nearest first.
pub fn spaces_above(db: &Read<'_>, id: &SpaceId, agents: &TrackedAgents) -> Result<Vec<SpaceId>> {
    let agents = agents.with_reporting(db.state());
    let mut found = Vec::new();
    for space in above(db.state(), id) {
        if agents.has(db, &space)? {
            found.push(space);
        }
    }
    Ok(found)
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

/// The receiver from the space `id` up, from the depth `from`: the first
/// space there with an agent, or above `id` that this machine has not. A
/// space this machine no longer has leads nowhere but to space 0.
fn receiver(db: &Read<'_>, id: &SpaceId, agents: &TrackedAgents, from: usize) -> Result<Receiver> {
    let agents = agents.with_reporting(db.state());
    let line = std::iter::once(id.clone()).chain(above(db.state(), id));
    for (depth, space) in line.enumerate().skip(from) {
        let here = crate::spaces::exists(db.state(), &space);
        if agents.has(db, &space)? || (depth > 0 && !here) {
            return Ok(match here {
                true => Receiver::Here(space),
                false => Receiver::Elsewhere(space),
            });
        }
    }
    Ok(Receiver::Here(SpaceId::root()))
}

/// The space `id` as a record names another space; none once it is gone.
pub fn space_ref_of(state: &State, id: &SpaceId) -> Option<SpaceRef> {
    let space = crate::spaces::space(state, id)?;
    let workspace = crate::spaces::workspace_row(state, id);
    Some(SpaceRef {
        id: space.id.clone(),
        name: space.record.name.clone(),
        worktree: workspace.map(|workspace| RefWorktree {
            branch: match &workspace.head {
                StoredHead::Branch(branch) => Some(branch.clone()),
                StoredHead::Commit { .. } => None,
            },
        }),
    })
}

/// The spaces above the space `id`, nearest first.
pub fn ancestors(state: &State, id: &SpaceId) -> Vec<SpaceRef> {
    let mut ancestors = ancestors_among(state, std::slice::from_ref(id));
    ancestors.remove(id).unwrap_or_default()
}

/// The spaces above each of `ids`, nearest first, as [`ancestors`] lists
/// them; none for a space without any.
pub fn ancestors_among(state: &State, ids: &[SpaceId]) -> HashMap<SpaceId, Vec<SpaceRef>> {
    (ids.iter())
        .map(|id| {
            let line = above(state, id).into_iter();
            let named = line.filter_map(|space| space_ref_of(state, &space));
            (id.clone(), named.collect::<Vec<_>>())
        })
        .filter(|(_, named)| !named.is_empty())
        .collect()
}

/// Each of `ids` that this machine has, as a record names it.
pub fn space_refs(state: &State, ids: &[SpaceId]) -> HashMap<SpaceId, SpaceRef> {
    (ids.iter())
        .filter_map(|id| Some((id.clone(), space_ref_of(state, id)?)))
        .collect()
}

#[cfg(test)]
mod tests;
