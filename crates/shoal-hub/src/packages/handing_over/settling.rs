use anyhow::Result;
use shoal_daemon_base::claims::Claim;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::link::{Call, Reply};

use super::decide::Event;
use super::leaving;
use super::records::{self, HandingState};
use crate::{Hub, daemon::Daemon, log, session::unexpected};

impl Hub {
    pub(super) async fn forget_handed_over(&self) {
        let unconfirmed = |state| state != HandingState::Unconfirmed;
        let forgot =
            (self.store).write(move |tx| records::change_each(tx, unconfirmed, Event::Back));
        if let Err(error) = forgot.await {
            log!("hub: could not forget the hand-overs that ended: {error:#}");
        }
    }

    /// A claim on each release carries it from
    /// the question to the record of its answer, so no other settlement or
    /// hand-over of the space acts between them.
    pub(crate) async fn settle_unconfirmed(
        &self,
        daemon: &dyn Daemon,
        ask: impl AsyncFnOnce(Call) -> Result<Reply>,
    ) {
        let claimed = match self.claim_unconfirmed().await {
            Ok(claimed) => claimed,
            Err(error) => return log!("hub: could not claim the unconfirmed releases: {error:#}"),
        };
        if claimed.is_empty() {
            return;
        }
        let spaces: Vec<SpaceId> = claimed.iter().map(|(space, _)| space.clone()).collect();
        let unchosen = match ask(Call::Unconfirmed {
            spaces: spaces.clone(),
        })
        .await
        {
            Ok(Reply::Unchosen(unchosen)) => unchosen,
            Ok(reply) => return log!("hub: {:#}", unexpected(reply)),
            Err(error) => {
                return log!(
                    "hub: could not ask the hub about the unconfirmed releases: {error:#}"
                );
            }
        };
        let went = (spaces.into_iter()).filter(|space| !unchosen.contains(space));
        self.record_answered(went.collect(), true).await;
        // Each resumes before its answer is recorded, so a crash between
        // the two asks the hub again rather than leave it stopped.
        for space in unchosen {
            self.resume_unchosen(daemon, &space).await;
            self.record_answered(vec![space], false).await;
        }
        for (space, claim) in claimed {
            leaving::end_release(claim, &space).await;
        }
    }

    async fn claim_unconfirmed(&self) -> Result<Vec<(SpaceId, Claim)>> {
        let mut claimed = Vec::new();
        for space in records::unconfirmed(&self.store.state())? {
            let id = space.clone();
            let taken =
                (self.claims).try_take_recorded(leaving::release_step(&space), move |tx, claim| {
                    if records::state(&tx.state(), &id)? != Some(HandingState::Unconfirmed) {
                        return Ok(None);
                    }
                    records::claim(tx, &id, claim).map(Some)
                });
            if let Some((claim, ())) = taken.await? {
                claimed.push((space, claim));
            }
        }
        Ok(claimed)
    }

    async fn record_answered(&self, spaces: Vec<SpaceId>, went: bool) {
        let settled = self.store.write(move |tx| {
            for space in &spaces {
                records::change(tx, space, Event::Answered { went })?;
            }
            Ok(())
        });
        if let Err(error) = settled.await {
            log!("hub: could not record the hub's answer about its releases: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests;
