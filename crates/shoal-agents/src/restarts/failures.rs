//! The alerts of the restarts the daemon carries out that fail with no
//! request left to hear it, recorded in the write that ends the restart.
use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::alerts::{About, AlertKind, NewAlert};
use shoal_daemon_base::notifications::{self, Alerted};
use shoal_protocol::space_names::SpaceName;
use shoal_store::Write;
use shoal_store::operations::OperationId;

use super::answers::Answers;
use super::record::Recorded;
use super::waiters::Waiters;
use crate::daemon::AlertRecords;
use crate::follow_ups::FollowUps;

/// Why a restart under way fails. Only this module's parent makes one, so a
/// failure goes through the writers that record its alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reason<'a>(pub(super) &'a str);

/// What records the alert of a failed restart in the write that ends it.
#[derive(Clone)]
pub struct Failures {
    alerts: Arc<dyn AlertRecords>,
    pub(super) answers: Answers,
    pub(super) waiters: Waiters,
}

impl Failures {
    pub fn new(alerts: Arc<dyn AlertRecords>) -> Self {
        Self {
            alerts,
            answers: Answers::default(),
            waiters: Waiters::default(),
        }
    }

    /// Whether whoever asked for `recorded`, the restart of `generation`,
    /// still waits to hear how it ends: with a request for it, or for one of
    /// `kept`, the kept restarts whose requests hear its end.
    fn asker_hears(
        &self,
        recorded: &Recorded,
        (generation, kept): (OperationId, &[OperationId]),
    ) -> bool {
        let (id, asked_by) = (&recorded.space_id, recorded.asked_by.as_ref());
        self.answers.any_request(generation, asked_by)
            || (kept.iter()).any(|kept| self.waiters.any_waits(id, *kept, asked_by))
    }

    /// Tell the space that asked for `recorded`, the restart of the first of
    /// `generations`, that it failed for `reason`, or else the user, unless a
    /// request of the one who asked still waits to hear it, for that restart
    /// or one of the kept ones beside it, or the restart's space is gone.
    pub(super) fn alert(
        &self,
        tx: &Write<'_>,
        recorded: &Recorded,
        generations: (OperationId, &[OperationId]),
        reason: &str,
    ) -> Result<FollowUps> {
        let id = &recorded.space_id;
        if self.asker_hears(recorded, generations) {
            return Ok(FollowUps::default());
        }
        let Some(facts) = shoal_store::spaces::facts(&tx.state(), id) else {
            return Ok(FollowUps::default());
        };
        let name = SpaceName::from(facts.name);
        let kind = AlertKind::RecoveryBlocked;
        let shown = shoal_store::spaces::shown(&tx.state(), id);
        let message = format!(
            "The agent of {name} did not restart: {reason}. Run `shoal restart {shown}` if it still runs, or `shoal resume {shown}` if it stopped."
        );
        if let Some(asker) = &recorded.asked_by
            && let Some(alerted) = (self.alerts).tell_space(tx, asker, kind, message.clone())?
        {
            return Ok(FollowUps::alerted(alerted));
        }
        let alert = NewAlert::shoal(kind, About::space(&name, id), message);
        let recorded = notifications::insert(tx, &alert)?;
        Ok(FollowUps::alerted(Alerted {
            user: recorded.new,
            ..Alerted::default()
        }))
    }
}

#[cfg(test)]
mod tests;
