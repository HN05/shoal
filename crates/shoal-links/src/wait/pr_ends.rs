use anyhow::Result;
use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_forge_types::{items::link::LinkKind, updates::UpdateKind};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{alerts::AlertKind, space_names::SpaceName};
use shoal_store::{Write, tree::TrackedAgents};

use crate::{daemon::Records, follow_ups::FollowUps};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrEnd {
    Merged,
    Closed,
}

impl PrEnd {
    pub fn of(kind: LinkKind, update: UpdateKind) -> Option<Self> {
        match (kind, update) {
            (LinkKind::Pr, UpdateKind::Merged) => Some(Self::Merged),
            (LinkKind::Pr, UpdateKind::Closed) => Some(Self::Closed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrEnded {
    pub id: SpaceId,
    pub name: SpaceName,
    pub url: String,
    pub end: PrEnd,
}

impl PrEnded {
    pub fn notice(&self) -> String {
        match self.end {
            PrEnd::Merged => format!("PR merged: {}", self.url),
            PrEnd::Closed => format!("PR closed unmerged: {}", self.url),
        }
    }
}

/// Record the notice of `ended` for the coordinator of its space in `tx`,
/// the write that sees the end. The user hears of the PR elsewhere, so
/// space 0 takes nothing.
pub fn tell_coordinator(
    tx: &Write<'_>,
    records: &dyn Records,
    agents: &TrackedAgents,
    ended: &PrEnded,
) -> Result<FollowUps> {
    let about = About::space(&ended.name, &ended.id);
    let alert = NewAlert::shoal(AlertKind::PrEnded, about, ended.notice());
    let alerted = (records.alerts()).tell_coordinator_in(tx, agents, &alert, false)?;
    Ok(FollowUps::alerted(alerted))
}

#[cfg(test)]
mod tests;
