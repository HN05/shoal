//! A machine coming back after it handed its spaces over: it forgets the
//! hand-overs that ended, and asks the hub about each release the hub never
//! confirmed. A space still its own gets back what it saved.
use anyhow::Result;
use shoal_daemon_base::{alerts::About, claims::Claim};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    alerts::AlertKind,
    hub::link::{Call, Reply},
};

use super::decide::Event;
use super::leaving;
use super::records::{self, HandingState};
use crate::{Hub, daemon::Daemon, log, session::unexpected};

impl Hub {
    /// Forget each hand-over of this machine that ended as it is back: the
    /// hub retires the spaces that went once it names them, and a later
    /// hand-over tries those that stayed or that a restart cut off. A
    /// release the hub never confirmed waits for its answer.
    pub(super) async fn forget_handed_over(&self) {
        let unconfirmed = |state| state != HandingState::Unconfirmed;
        let forgot =
            (self.store).write(move |tx| records::change_each(tx, unconfirmed, Event::Back));
        if let Err(error) = forgot.await {
            log!("hub: could not forget the hand-overs that ended: {error:#}");
        }
    }

    /// Ask the hub, with `ask`, about each space this machine released
    /// without the hub's confirmation, as once its link opened again. The
    /// spaces that went retire once the hub names them. Each one still this
    /// machine's own gets back what it saved, as `shoal resume` brings it,
    /// and the user hears of it. A claim on each release carries it from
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

    /// Claim the release of each space this machine released without the
    /// hub's confirmation that no claim carries on, while it still waits
    /// for the hub's answer.
    async fn claim_unconfirmed(&self) -> Result<Vec<(SpaceId, Claim)>> {
        let mut claimed = Vec::new();
        for space in self.store.read(records::unconfirmed).await? {
            let id = space.clone();
            let taken =
                (self.claims).try_take_recorded(leaving::release_step(&space), move |tx, claim| {
                    if records::state(tx, &id)? != Some(HandingState::Unconfirmed) {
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

    /// Record the hub's answer that the `spaces` this machine released
    /// without its confirmation `went` to another machine, or not.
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

    /// Bring back what the space `id` saved, which this machine released
    /// while the hub chose no other machine for it, and tell the user.
    async fn resume_unchosen(&self, daemon: &dyn Daemon, id: &SpaceId) {
        let (about, shown, selector) = match daemon.spaces().find_space(id).await {
            Ok(Some(space)) => (
                About::space(&space.name, &space.id),
                format!("{} ({})", space.name, space.number),
                space.number.to_string(),
            ),
            _ => (About::named(None), id.to_string(), id.to_string()),
        };
        let left = "which this machine handed over while the hub's answer never came, went to no other machine";
        let message = match daemon.agents().resume_space(id).await {
            Ok(()) => format!("{shown}, {left}, so it continues here"),
            Err(error) => format!(
                "{shown}, {left}, but did not resume here: {error:#}; shoal resume {selector} continues it"
            ),
        };
        (self.notify(daemon, about, AlertKind::HandoverFailed, message)).await;
    }
}

#[cfg(test)]
mod tests;
