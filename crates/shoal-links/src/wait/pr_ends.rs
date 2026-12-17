use shoal_daemon_base::{
    alerts::{About, NewAlert},
    log,
    notifications::Source,
};
use shoal_forge_types::{items::link::LinkKind, updates::UpdateKind};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{alerts::AlertKind, space_names::SpaceName};

use crate::daemon::Daemon;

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

/// The user hears of the PR elsewhere, so space 0 takes nothing.
pub async fn tell_coordinator(daemon: &dyn Daemon, ended: &PrEnded) {
    let about = About::space(&ended.name, &ended.id);
    let alert = NewAlert::shoal(AlertKind::PrEnded, about, ended.notice());
    let told = daemon.coordinators().tell(alert, false, Source::Daemon);
    if let Err(error) = told.await {
        log!(
            "coordinator of {} not told {}: {error:#}",
            ended.id,
            ended.url
        );
    }
}

#[cfg(test)]
mod tests;
