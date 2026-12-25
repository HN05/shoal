use std::collections::{BTreeSet, HashSet};

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::watches::{Changes, Watch};
use shoal_store::{Read, tree::OwnAgents};

use super::{Work, inputs};
use crate::{Agents, away::work, daemon::Records, state::AgentState, turn_state};

pub struct Following {
    changes: Watch,
    contributions: Option<Contributions>,
    pending: Option<Changes>,
}

impl Following {
    /// Registers before the first read, so that a change during a read waits
    /// for the next one.
    pub fn new(agents: &Agents) -> Self {
        Self {
            changes: inputs::watch(agents),
            contributions: None,
            pending: None,
        }
    }

    pub async fn changed(&mut self) {
        let changes = self.changes.changed().await;
        self.pending = Some(inputs::combined(self.pending.take(), changes));
    }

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

    pub(super) fn kept(&self) -> Option<&Contributions> {
        self.contributions.as_ref()
    }

    pub(super) fn forget(&mut self) {
        self.contributions = None;
        self.pending = None;
    }
}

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

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Contribution {
    working: bool,
    watching: bool,
    handing: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Contributions {
    working: BTreeSet<SpaceId>,
    watching: BTreeSet<SpaceId>,
    handing: BTreeSet<SpaceId>,
}

impl Contributions {
    pub fn has(&self, work: Work) -> bool {
        let watches = work == Work::TurnsAndWatches && !self.watching.is_empty();
        !self.working.is_empty() || watches
    }

    pub fn has_work_to_hand_over(&self) -> bool {
        !self.handing.is_empty()
    }

    pub(super) fn read(db: &Read, records: &dyn Records, own: &OwnAgents) -> Result<Self> {
        let spaces = shoal_store::spaces::space_rows(db.state()).map(|row| row.id.clone());
        let mut contributions = Self::default();
        contributions.reread(db, records, own, work::candidates(db.state(), spaces))?;
        Ok(contributions)
    }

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

    fn by_kind(&self) -> [(&'static str, &BTreeSet<SpaceId>); 3] {
        [
            ("working", &self.working),
            ("watching", &self.watching),
            ("handing", &self.handing),
        ]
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

impl std::fmt::Display for Contributions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kinds = self.by_kind().into_iter();
        let mut held = kinds.filter(|(_, spaces)| !spaces.is_empty()).peekable();
        if held.peek().is_none() {
            return f.write_str("no space");
        }
        for (index, (kind, spaces)) in held.enumerate() {
            let spaces: Vec<&str> = spaces.iter().map(SpaceId::as_str).collect();
            let separator = if index == 0 { "" } else { "; " };
            write!(f, "{separator}{kind} {}", spaces.join(", "))?;
        }
        Ok(())
    }
}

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
