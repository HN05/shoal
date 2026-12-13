use std::time::Duration;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_store::Write;

use super::{PlannedRestart, silence::Moment};
use crate::{
    member::LONGEST_RECONNECT,
    members::record::{self, StoredMember},
    time::UnixTime,
};

/// Added to a refused member's longest reconnect wait, since its attempt to
/// connect and its proof take time too.
const GRACE: Duration = Duration::from_secs(5 * 60);

pub(super) const SILENCE: Duration = LONGEST_RECONNECT.saturating_add(GRACE);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct ProvenRefusals {
    pub last_at: UnixTime,
    pub at_risk: bool,
}

impl ProvenRefusals {
    /// A refused member reports nothing, so the risk
    /// the hub knew stays: from its report, from going dark, from its
    /// planned restart's drop, or from its refusals before.
    pub(super) fn heard(stored: &StoredMember, at: UnixTime, reported_at_risk: bool) -> Self {
        let restart_at_risk = matches!(
            stored.restart,
            Some(PlannedRestart::Away { at_risk: true, .. })
        );
        let refused_at_risk = stored.refused.is_some_and(|refused| refused.at_risk);
        Self {
            last_at: at,
            at_risk: reported_at_risk
                || stored.dark_at.is_some()
                || restart_at_risk
                || refused_at_risk,
        }
    }

    pub(super) fn dark_at(self, moment: Moment) -> Option<UnixTime> {
        let heard = self.last_at.max(moment.listening_since);
        (self.at_risk && moment.now >= heard + SILENCE).then_some(heard)
    }
}

pub(crate) fn hear(
    tx: &Write<'_>,
    member: &MemberId,
    at: UnixTime,
    reported_at_risk: bool,
) -> Result<()> {
    let Some(stored) = record::stored(&tx.state(), member).cloned() else {
        return Ok(());
    };
    let refused = ProvenRefusals::heard(&stored, at, reported_at_risk);
    super::forget(tx, member)?;
    record::update(tx, member, |stored| stored.refused = Some(refused)).map(drop)
}

#[cfg(test)]
mod tests;
