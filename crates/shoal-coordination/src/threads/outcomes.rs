//! How a thread's record holds its outcome: the kind, and what else the
//! outcome says beside it.
use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::threads::{CloseCause, Outcome, OutcomeKind};

use crate::item_numbers::ItemNumber;

/// What an outcome says beside its kind.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Details {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    of: Option<ItemNumber>,
    /// Why Shoal closed the thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cause: Option<CloseCause>,
}

impl Details {
    pub(super) fn is_empty(&self) -> bool {
        matches!(
            self,
            Self {
                reason: None,
                issue: None,
                of: None,
                cause: None
            }
        )
    }
}

/// The kind of `outcome` and what else it says.
pub(super) fn split(outcome: &Outcome) -> (OutcomeKind, Details) {
    let mut details = Details::default();
    match outcome.clone() {
        Outcome::Answered | Outcome::Done | Outcome::Fixed => {}
        Outcome::FalsePositive { reason } | Outcome::WontFix { reason } => {
            details.reason = Some(reason);
        }
        Outcome::Withdrawn { reason } => details.reason = reason,
        Outcome::Deferred { issue } => details.issue = Some(issue),
        Outcome::Duplicate { of } => details.of = Some(of),
        Outcome::Closed { cause } => details.cause = Some(cause),
    }
    (outcome.kind(), details)
}

/// The outcome of the kind `kind` that `details` complete, refused when
/// they hold what the kind does not take or lack what it does.
pub(super) fn outcome(kind: OutcomeKind, details: Details) -> Result<Outcome> {
    let Details {
        reason,
        issue,
        of,
        cause,
    } = details;
    Ok(match (kind, cause, reason, issue, of) {
        (OutcomeKind::Answered, None, None, None, None) => Outcome::Answered,
        (OutcomeKind::Done, None, None, None, None) => Outcome::Done,
        (OutcomeKind::Fixed, None, None, None, None) => Outcome::Fixed,
        (OutcomeKind::FalsePositive, None, Some(reason), None, None) => {
            Outcome::FalsePositive { reason }
        }
        (OutcomeKind::WontFix, None, Some(reason), None, None) => Outcome::WontFix { reason },
        (OutcomeKind::Deferred, None, None, Some(issue), None) => Outcome::Deferred { issue },
        (OutcomeKind::Duplicate, None, None, None, Some(of)) => Outcome::Duplicate { of },
        (OutcomeKind::Withdrawn, None, reason, None, None) => Outcome::Withdrawn { reason },
        (OutcomeKind::Closed, Some(cause), None, None, None) => Outcome::Closed { cause },
        (kind, ..) => bail!("a {kind} outcome does not take what its thread's record holds"),
    })
}

#[cfg(test)]
mod tests;
