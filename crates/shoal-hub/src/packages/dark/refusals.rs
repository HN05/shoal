//! The hub's record of a member it refuses for its version, which proves
//! its key in answer and so counts as back, until a link of it opens.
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

/// How long beyond its longest wait before opening its link again a
/// refused member may take to be refused again: its attempt to connect
/// and its proof take time too.
const GRACE: Duration = Duration::from_secs(5 * 60);

/// How long after the last refusal the hub heard of a member it hears none
/// before that silence counts as the end of a link.
pub(super) const SILENCE: Duration = LONGEST_RECONNECT.saturating_add(GRACE);

/// The proven refusals of a member: when the last one came, and whether
/// the hub last knew it to be at risk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct ProvenRefusals {
    pub last_at: UnixTime,
    pub at_risk: bool,
}

impl ProvenRefusals {
    /// The refusals once another came `at`, for a member the hub records
    /// as `stored` and whose last capacity report said whether it was
    /// `reported_at_risk`. A refused member reports nothing, so the risk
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

    /// When the member went dark as of `moment`: from the last refusal the
    /// hub heard, or from when it began listening without a gap if that
    /// came later, once [`SILENCE`] passed since then while it was at risk;
    /// none otherwise.
    pub(super) fn dark_at(self, moment: Moment) -> Option<UnixTime> {
        let heard = self.last_at.max(moment.listening_since);
        (self.at_risk && moment.now >= heard + SILENCE).then_some(heard)
    }
}

/// Record that `member` proved its key in answer to a refusal at `at`,
/// while its last capacity report said whether it was `reported_at_risk`:
/// it is back, so it is no longer dark nor away for a planned restart.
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
