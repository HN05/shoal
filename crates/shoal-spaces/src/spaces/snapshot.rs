//! The snapshots of what the store records of spaces, which their states
//! derive from: read in the caller's transaction, through `Records` for
//! what other subsystems record. A read of several spaces reads each record
//! once for all of them, so a listing makes as many queries as a read of
//! one space.
use shoal_store::{Read, State};
use std::collections::{BTreeSet, HashMap, HashSet};

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_state::{ClaimRecords, CompletedAncestor, SpaceSnapshot, SpaceState};
use shoal_protocol::transfer::MovePhase;
use shoal_store::among::Among;

use crate::daemon::Records;
use crate::model::{Completion, SpaceRef};
use crate::state::WorkspaceState;

mod agents;
mod claims;

/// The state of the space `id`, as the store records it.
pub fn state(db: &Read<'_>, records: &dyn Records, id: &SpaceId) -> Result<SpaceState> {
    let found = Found::read(db, records, std::slice::from_ref(id))?;
    Ok(SpaceState::of(&found.snapshot(id)))
}

/// The state of each of the spaces `ids`, as the store records it.
pub fn states(
    db: &Read<'_>,
    records: &dyn Records,
    ids: &[SpaceId],
) -> Result<HashMap<SpaceId, SpaceState>> {
    let found = Found::read(db, records, ids)?;
    Ok((ids.iter())
        .map(|id| (id.clone(), SpaceState::of(&found.snapshot(id))))
        .collect())
}

/// What a read of several spaces found, by space: of the spaces read, and
/// of those their snapshots name, the spaces above them.
struct Found {
    ancestors: HashMap<SpaceId, Vec<SpaceRef>>,
    worktrees: HashMap<SpaceId, WorkspaceState>,
    moving: HashMap<SpaceId, MovePhase>,
    completions: HashMap<SpaceId, Completion>,
    blocked: HashSet<SpaceId>,
    agents: agents::Agents,
    claims: claims::Claims,
}

impl Found {
    fn read(db: &Read<'_>, records: &dyn Records, ids: &[SpaceId]) -> Result<Self> {
        let among = Among::new(ids);
        let ancestors = shoal_store::tree::ancestors_among(db.state(), ids);
        let around = around(ids, &ancestors);
        let mut blocked = crate::progress::blocked_among(db.state(), &among);
        blocked.extend(
            ids.iter()
                .filter(|id| {
                    !records
                        .queue()
                        .launch_waits(db.state(), id)
                        .targets
                        .is_empty()
                })
                .cloned(),
        );
        Ok(Self {
            worktrees: worktree_states(db.state(), ids),
            moving: super::export::records::carrying_phases(db.state(), ids)?,
            completions: crate::spaces::done::rows::read_among(db.state(), around.ids()),
            blocked,
            agents: agents::Agents::read(db.state(), records, &around)?,
            claims: claims::Claims::read(db, records, &among)?,
            ancestors,
        })
    }

    fn snapshot(&self, id: &SpaceId) -> SpaceSnapshot {
        SpaceSnapshot {
            worktree: self.worktrees.get(id).copied(),
            moving: self.moving.get(id).copied(),
            agent: self.agents.of(id),
            completion: self.completions.get(id).cloned(),
            blocked: self.blocked.contains(id),
            claims: self.claim_records(id),
        }
    }

    fn claim_records(&self, id: &SpaceId) -> ClaimRecords {
        let ancestors = self.ancestors.get(id).map_or(&[][..], Vec::as_slice);
        ClaimRecords {
            completed_ancestor: self.completed_ancestor(ancestors),
            above: (ancestors.iter())
                .map(|ancestor| self.agents.of(&ancestor.id))
                .collect(),
            ..self.claims.of(id)
        }
    }

    /// The nearest of `ancestors` whose completion asked for cleanup.
    /// Whether that completion stands at the space's HEAD is a live check.
    fn completed_ancestor(&self, ancestors: &[SpaceRef]) -> Option<CompletedAncestor> {
        let completed = (ancestors.iter()).find(|ancestor| {
            (self.completions.get(&ancestor.id)).is_some_and(|completion| completion.cleanup)
        })?;
        Some(CompletedAncestor {
            id: completed.id.clone(),
            name: completed.name.clone(),
        })
    }
}

/// The spaces `ids`, with the `ancestors` their snapshots read the
/// records of.
fn around(ids: &[SpaceId], ancestors: &HashMap<SpaceId, Vec<SpaceRef>>) -> Among {
    let above = ancestors.values().flatten().map(|ancestor| &ancestor.id);
    let spaces: BTreeSet<&SpaceId> = ids.iter().chain(above).collect();
    Among::new(spaces)
}

/// The worktree state of each workspace `among` covers.
fn worktree_states(state: &State, ids: &[SpaceId]) -> HashMap<SpaceId, WorkspaceState> {
    (ids.iter())
        .filter_map(|id| Some((id.clone(), shoal_store::spaces::workspace_state(state, id)?)))
        .collect()
}

#[cfg(test)]
mod tests;
