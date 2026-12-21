//! Which spaces hold the machine awake under each kind of work, kept per
//! space so that a change rereads only the spaces it affects.
use std::collections::{BTreeSet, HashSet};

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::watches::{Changes, Watch};
use shoal_store::{Read, tree::OwnAgents};

use super::{Work, inputs};
use crate::{Agents, away::work, daemon::Records, state::AgentState, turn_state};

/// The contributions, kept current from the record changes that affect
/// them.
pub struct Following {
    changes: Watch,
    /// None until read, after a failed read, and while nothing reads them.
    contributions: Option<Contributions>,
    /// The changes since the contributions were read.
    pending: Option<Changes>,
}

impl Following {
    /// Register for the changes before the first read, so that a change
    /// during a read waits for the next one.
    pub fn new(agents: &Agents) -> Self {
        Self {
            changes: inputs::watch(agents),
            contributions: None,
            pending: None,
        }
    }

    /// Wait for a change that may change a contribution.
    pub async fn changed(&mut self) {
        let changes = self.changes.changed().await;
        self.pending = Some(inputs::combined(self.pending.take(), changes));
    }

    /// The contributions now, rereading the spaces that the changes since
    /// the last read affect. After a failed read, the next one reads every
    /// space.
    pub async fn current(&mut self, agents: &Agents) -> Result<&Contributions> {
        if let Some(changes) = self.changes.drain() {
            self.pending = Some(inputs::combined(self.pending.take(), changes));
        }
        let (kept, pending) = (self.contributions.take(), self.pending.take());
        let contributions = match (kept, pending) {
            (Some(kept), None) => kept,
            (kept, pending) => {
                let own = agents.own_agents().await?;
                let records = agents.records.clone();
                let read = move |db: &Read| refreshed(db, &*records, &own, kept, pending);
                agents.store.read(read).await?
            }
        };
        Ok(self.contributions.insert(contributions))
    }

    /// Stop keeping the contributions while nothing reads them, so that
    /// the next read reads every space.
    pub(super) fn forget(&mut self) {
        self.contributions = None;
        self.pending = None;
    }
}

/// The `kept` contributions with the spaces `pending` affects read again
/// from `db`, or every space read when none are kept or the changes were
/// lost.
fn refreshed(
    db: &Read,
    records: &dyn Records,
    own: &OwnAgents,
    kept: Option<Contributions>,
    pending: Option<Changes>,
) -> Result<Contributions> {
    let affected = pending.map(|changes| inputs::affected(db.state(), changes));
    match (kept, affected) {
        (Some(kept), None) => Ok(kept),
        (Some(mut kept), Some(Some(spaces))) => {
            kept.reread(db, records, own, spaces)?;
            Ok(kept)
        }
        _ => Contributions::read(db, records, own),
    }
}

/// What one space contributes to keeping the machine awake.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Contribution {
    /// Its agent works on a turn.
    working: bool,
    /// Its agent is idle, or asleep between turns, while it receives the
    /// activity of an open PR, which Shoal delivers to it as its next turn.
    watching: bool,
    /// It has something to do that a hand-over would take.
    handing: bool,
}

/// The spaces that hold the machine awake, by what each contributes.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Contributions {
    working: BTreeSet<SpaceId>,
    watching: BTreeSet<SpaceId>,
    handing: BTreeSet<SpaceId>,
}

impl Contributions {
    /// Whether agents have the `work` that holds the machine awake.
    pub fn has(&self, work: Work) -> bool {
        let watches = work == Work::TurnsAndWatches && !self.watching.is_empty();
        !self.working.is_empty() || watches
    }

    /// Whether a space has something to do that a hand-over would take.
    pub fn has_work_to_hand_over(&self) -> bool {
        !self.handing.is_empty()
    }

    /// Read every space's contribution from `db`, while the spaces `own`
    /// have agents of their own.
    pub(super) fn read(db: &Read, records: &dyn Records, own: &OwnAgents) -> Result<Self> {
        let spaces = shoal_store::spaces::space_rows(db.state()).map(|row| row.id.clone());
        let mut contributions = Self::default();
        contributions.reread(db, records, own, work::candidates(db.state(), spaces))?;
        Ok(contributions)
    }

    /// Read the contributions of `spaces` from `db` again, keeping the
    /// others.
    pub(super) fn reread(
        &mut self,
        db: &Read,
        records: &dyn Records,
        own: &OwnAgents,
        spaces: HashSet<SpaceId>,
    ) -> Result<()> {
        for id in spaces {
            let contribution = contribution(db, records, own, &id)?;
            self.set(id, contribution);
        }
        Ok(())
    }

    fn set(&mut self, id: SpaceId, contribution: Contribution) {
        let sets = [
            (&mut self.working, contribution.working),
            (&mut self.watching, contribution.watching),
            (&mut self.handing, contribution.handing),
        ];
        for (set, contributes) in sets {
            match contributes {
                true => set.insert(id.clone()),
                false => set.remove(&id),
            };
        }
    }
}

/// What the space `id` contributes in `db`, while the spaces `own` have
/// agents of their own.
fn contribution(
    db: &Read,
    records: &dyn Records,
    own: &OwnAgents,
    id: &SpaceId,
) -> Result<Contribution> {
    let state = db.state();
    let turn = turn_state::get(state, id).map(|status| status.state);
    let rests = match turn {
        Some(turn) => turn == AgentState::Idle,
        None => crate::queue::asleep::between_turns(state, id),
    };
    let watching = rests && records.links().receives_open_pr_activity(db, id, own)?;
    let open = shoal_store::spaces::exists(state, id) && !records.spaces().space_done(state, id);
    Ok(Contribution {
        working: turn == Some(AgentState::Working),
        watching,
        handing: work::has_work(state, id, open)?,
    })
}

#[cfg(test)]
mod tests;
