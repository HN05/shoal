//! Continuing the pending review of a reviewer whose agent restores.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use crate::{daemon::Records, follow_ups::FollowUps, log, messages};
use shoal_daemon_base::alerts::{About, AlertKind, NewAlert};
use shoal_daemon_base::signals::Wake;

/// Ask the agent of the space `id`, which the transaction restores, to
/// continue the review it has pending. An agent stopped between turns
/// restores without a prompt unless an alert waits for it. A refused alert
/// leaves the restore to go on without it.
pub(crate) fn continue_review(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &SpaceId,
) -> Result<FollowUps> {
    let Some(message) = records.reviews().continue_message(&tx.state(), id) else {
        return Ok(FollowUps::default());
    };
    let alert = NewAlert::shoal(AlertKind::AgentResumed, About::default(), message);
    match messages::offer_in(tx, records, id, &alert, false)? {
        Ok(queued) => Ok(FollowUps::wake_if(queued.new, Wake::Messages)),
        Err(refused) => {
            log!("the agent of {id} is not told to continue its review: {refused}");
            Ok(FollowUps::default())
        }
    }
}
