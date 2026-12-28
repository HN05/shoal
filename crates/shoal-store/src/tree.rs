use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{RefWorktree, SpaceRef};

use crate::workspace_records::StoredHead;

use crate::{Read, State};

/// An agent counts whether it reports turn states from hooks or not, as
/// custom and Happy agents do not.
#[derive(Debug, Clone, Default)]
pub struct TrackedAgents(Vec<SpaceId>);

impl TrackedAgents {
    pub fn of(agents: &[SpaceId]) -> Self {
        Self(agents.to_vec())
    }

    pub fn spaces(&self) -> &[SpaceId] {
        &self.0
    }

    /// Counts those whose agent reports its turn state in `state` and those
    /// whose agent a queued restore starts, as [`has_agent`] counts.
    pub fn with_reporting(&self, state: &State) -> AgentSpaces {
        let mut agents = self.0.clone();
        agents.extend(crate::agent_states::reporting_spaces(state));
        agents.extend(crate::agent_queue::restore_spaces(state).cloned());
        AgentSpaces(agents)
    }

    /// [`runs_agent`] reads it as `?2`.
    pub fn parameter(&self) -> String {
        ids_parameter(&self.0)
    }
}

/// [`TrackedAgents::with_reporting`] alone makes it.
#[derive(Debug, Clone)]
pub struct AgentSpaces(Vec<SpaceId>);

impl AgentSpaces {
    pub fn has(&self, db: &Connection, id: &SpaceId) -> Result<bool> {
        crate::exists(
            db,
            &format!("SELECT 1 WHERE {}", has_agent("?1")),
            params![id, self.parameter()],
        )
    }

    /// [`has_agent`] reads it as `?2`.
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
    pub fn new(
        running: impl IntoIterator<Item = SpaceId>,
        waiting: impl IntoIterator<Item = SpaceId>,
    ) -> Self {
        Self {
            running: running.into_iter().collect(),
            waiting: waiting.into_iter().collect(),
        }
    }

    pub fn runs(&self, id: &SpaceId) -> bool {
        self.running.contains(id)
    }

    pub fn has(&self, id: &SpaceId) -> bool {
        self.runs(id) || self.waiting.contains(id)
    }

    /// [`has_own_agent`] reads it as `?2`.
    pub fn parameter(&self) -> String {
        let ids = self.running.union(&self.waiting).map(SpaceId::as_str);
        serde_json::Value::from(ids.collect::<Vec<_>>()).to_string()
    }
}

/// Nearest first, up to space 0 or the first space another machine runs. A
/// link that leads back into the line ends the walk.
pub fn above(state: &State, id: &SpaceId) -> Vec<SpaceId> {
    line_above(id, |at| {
        crate::parent_records::link(state, at).map(|link| link.parent_id.clone())
    })
}

/// Whether the space `id` is the machine's own work, such as a CI job, which
/// runs below the system space without any permission.
pub fn is_machine_work(state: &State, id: &SpaceId) -> bool {
    above(state, id).iter().any(SpaceId::is_system)
}

/// `id`'s own first, nearest first and those of one depth by ID. The walk
/// enters a space only while `enter` holds for it.
pub fn below(
    state: &State,
    id: &SpaceId,
    enter: impl FnMut(&SpaceId) -> bool,
) -> Vec<Vec<SpaceId>> {
    paths_below(id, |at| children(state, at), enter)
}

pub fn children(state: &State, parent: &SpaceId) -> Vec<SpaceId> {
    (crate::parent_records::children(state, parent))
        .map(|link| link.space_id.clone())
        .collect()
}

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

/// `id` first.
pub fn subtree(state: &State, id: &SpaceId) -> Vec<SpaceId> {
    (below(state, id, |_| true).into_iter())
        .filter_map(|mut path| path.pop())
        .collect()
}

/// One among the [`AgentSpaces`] bound as `?2`, which count a queued
/// restore, whose agent receives what arrived once it starts.
pub fn has_agent(column: &str) -> String {
    among_agents(column)
}

/// One among the tracked agents bound as parameter `?2`.
pub fn runs_agent(column: &str) -> String {
    among_agents(column)
}

/// One among the [`OwnAgents`] bound as parameter `?2`.
pub fn has_own_agent(column: &str) -> String {
    among_agents(column)
}

fn among_agents(column: &str) -> String {
    format!("({column} IN (SELECT value FROM json_each(?2)))")
}

/// As when its parent runs on another joined machine. Every machine has
/// space 0, so this is never space 0.
pub fn first_absent_above(state: &State, id: &SpaceId) -> Option<SpaceId> {
    (above(state, id).into_iter()).find(|space| !crate::spaces::exists(state, space))
}

/// Nearest first.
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Receiver {
    /// A space's agent, or space 0, which stands for the user.
    Here(SpaceId),
    /// The first space above that this machine has not, where the tree goes on.
    Elsewhere(SpaceId),
}

/// The nearest party above it that takes it, a space with an agent or else
/// space 0, or the first space above that this machine has not, where the
/// tree goes on first.
pub fn receiver_above(db: &Read<'_>, id: &SpaceId, agents: &TrackedAgents) -> Result<Receiver> {
    receiver(db, id, agents, 1)
}

/// Counts the space `id` itself, one of this machine's, as the nearest
/// party.
pub fn receiver_from(db: &Read<'_>, id: &SpaceId, agents: &TrackedAgents) -> Result<Receiver> {
    receiver(db, id, agents, 0)
}

/// The party an event goes to from `nearest`, or the one above it when
/// `past_acting`, as an agent's event in a space without an agent of its own
/// goes past its coordinator, which acts there. Returns whether the event
/// still goes past the nearest party, which `nearest` leaves for the machine
/// where the tree goes on.
pub fn past_acting(
    db: &Read<'_>,
    nearest: Receiver,
    agents: &TrackedAgents,
    past_acting: bool,
) -> Result<(Receiver, bool)> {
    match nearest {
        Receiver::Here(acting) if past_acting => Ok((receiver_above(db, &acting, agents)?, false)),
        nearest => Ok((nearest, past_acting)),
    }
}

/// A space this machine no longer has leads nowhere but to space 0.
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

/// None once it is gone.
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

/// Nearest first.
pub fn ancestors(state: &State, id: &SpaceId) -> Vec<SpaceRef> {
    let mut ancestors = ancestors_among(state, std::slice::from_ref(id));
    ancestors.remove(id).unwrap_or_default()
}

/// None for a space without any.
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

pub fn space_refs(state: &State, ids: &[SpaceId]) -> HashMap<SpaceId, SpaceRef> {
    (ids.iter())
        .filter_map(|id| Some((id.clone(), space_ref_of(state, id)?)))
        .collect()
}

#[cfg(test)]
mod tests;
