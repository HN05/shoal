//! The snapshots of what the store records of spaces, which their states
//! derive from: read in the caller's transaction, through `Records` for
//! what other subsystems record. A read of several spaces reads each record
//! once for all of them, so a listing makes as many queries as a read of
//! one space.
use std::collections::{BTreeSet, HashMap, HashSet};

use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_state::{ClaimRecords, CompletedAncestor, SpaceSnapshot, SpaceState};
use shoal_protocol::transfer::MovePhase;
use shoal_store::among::Among;

use crate::daemon::Records;
use crate::model::{Completion, SpaceRef};
use crate::state::WorkspaceState;

mod agents;
mod claims;

/// How a read takes a completion that does not decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decoding {
    /// It fails the read, as cleanup's must, since such a record is a store
    /// defect.
    Strict,
    /// It reads as none, and the daemon log says why, so lists still show
    /// the space.
    Shown,
}

/// The state of the space `id`, as the store records it.
pub fn state(
    db: &Connection,
    records: &dyn Records,
    id: &SpaceId,
    decoding: Decoding,
) -> Result<SpaceState> {
    let found = Found::read(db, records, std::slice::from_ref(id), decoding)?;
    Ok(SpaceState::of(&found.snapshot(id)))
}

/// The state of each of the spaces `ids`, as the store records it.
pub fn states(
    db: &Connection,
    records: &dyn Records,
    ids: &[SpaceId],
    decoding: Decoding,
) -> Result<HashMap<SpaceId, SpaceState>> {
    let found = Found::read(db, records, ids, decoding)?;
    Ok((ids.iter())
        .map(|id| (id.clone(), SpaceState::of(&found.snapshot(id))))
        .collect())
}

/// What a read of several spaces found, by space: of the spaces read, and
/// of those their snapshots name, the spaces above them and the chats in
/// their worktrees.
struct Found {
    ancestors: HashMap<SpaceId, Vec<SpaceRef>>,
    chats: HashMap<SpaceId, Vec<SpaceId>>,
    worktrees: HashMap<SpaceId, WorkspaceState>,
    moving: HashMap<SpaceId, MovePhase>,
    completions: HashMap<SpaceId, Completion>,
    blocked: HashSet<SpaceId>,
    agents: agents::Agents,
    claims: claims::Claims,
}

impl Found {
    fn read(
        db: &Connection,
        records: &dyn Records,
        ids: &[SpaceId],
        decoding: Decoding,
    ) -> Result<Self> {
        let among = Among::new(ids);
        let ancestors = shoal_store::tree::ancestors_among(db, &among)?;
        let chats = crate::chats::chats_within_among(db, &among)?;
        let around = around(ids, &ancestors, &chats);
        Ok(Self {
            worktrees: worktree_states(db, &among)?,
            moving: super::export::records::carrying_phases(db, &among)?,
            completions: completions(db, &around, decoding)?,
            blocked: crate::progress::blocked_among(db, &among)?,
            agents: agents::Agents::read(db, records, &around)?,
            claims: claims::Claims::read(db, records, &among, &around)?,
            ancestors,
            chats,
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
        let mut chats = self.chats.get(id).into_iter().flatten();
        ClaimRecords {
            chat_running: chats.clone().any(|chat| self.claims.executes(chat)),
            chat_recovery: chats.any(|chat| self.agents.recovers(chat)),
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

/// The spaces `ids`, with the `ancestors` and `chats` their snapshots
/// read the records of.
fn around(
    ids: &[SpaceId],
    ancestors: &HashMap<SpaceId, Vec<SpaceRef>>,
    chats: &HashMap<SpaceId, Vec<SpaceId>>,
) -> Among {
    let above = ancestors.values().flatten().map(|ancestor| &ancestor.id);
    let spaces: BTreeSet<&SpaceId> = (ids.iter())
        .chain(above)
        .chain(chats.values().flatten())
        .collect();
    Among::new(spaces)
}

/// The completion of each space `among` covers that has one, taken as
/// `decoding` says.
fn completions(
    db: &Connection,
    among: &Among,
    decoding: Decoding,
) -> Result<HashMap<SpaceId, Completion>> {
    let mut completions = HashMap::new();
    for (id, read) in crate::spaces::done::rows::read_among(db, among)? {
        let completion = match decoding {
            Decoding::Strict => Some(read?),
            Decoding::Shown => crate::spaces::done::rows::shown(&id, read.map(Some)),
        };
        if let Some(completion) = completion {
            completions.insert(id, completion);
        }
    }
    Ok(completions)
}

/// The worktree state of each workspace `among` covers.
fn worktree_states(db: &Connection, among: &Among) -> Result<HashMap<SpaceId, WorkspaceState>> {
    let sql = format!(
        "SELECT id,state FROM workspaces WHERE {}",
        Among::condition("id")
    );
    Ok(db
        .prepare_cached(&sql)?
        .query_map([among], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
