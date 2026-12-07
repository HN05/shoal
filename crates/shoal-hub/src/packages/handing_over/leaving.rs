//! The steps of a space's hand-over this machine records before each one
//! reaches the hub, with forgetting the space's restores once it leaves and
//! bringing them back once it stays after all.
use std::collections::HashSet;

use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::packages::Handed;

use super::decide::{self, Event};
use super::records;
use crate::{Hub, daemon::Daemon, log};

impl Hub {
    /// Leave the space `id` before the word that it leaves goes: record the
    /// release as unconfirmed, since the word may reach the hub whatever its
    /// answer, then forget what would start its agent here, so it does not
    /// come back at boot. The claim returned carries the step on until the release's
    /// outcome is recorded, so asking the hub about unconfirmed releases
    /// leaves this one to its answer, while a crash leaves it unclaimed,
    /// for that question to settle.
    pub(super) async fn leave_space(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> std::result::Result<Claim, String> {
        let releasing = self.record_releasing(id).await?;
        if let Err(error) = forget_starts(daemon, id).await {
            // Some restores may have gone before the cancelling failed.
            self.stays_after_leaving(daemon, id).await;
            end_release(releasing, id).await;
            return Err(format!("its restores here stay: {error:#}"));
        }
        Ok(releasing)
    }

    /// Record that the space `id` stays here, as `why` says.
    pub(super) async fn stays(&self, id: &SpaceId, why: String) -> Handed {
        self.record_handing(id, Event::Stays).await;
        Handed::Stayed(why)
    }

    /// Bring back what the space `id` saved, which stays here though this
    /// machine left it, as the hub refused the release, then record that it
    /// stays. A crash between the two leaves the release unconfirmed, which
    /// the hub's answer settles.
    pub(super) async fn stays_after_leaving(&self, daemon: &dyn Daemon, id: &SpaceId) {
        self.resume_left(daemon, id).await;
        self.record_handing(id, Event::Stays).await;
    }

    /// Record that this machine tells the hub it leaves the space `id`
    /// where the hub sends it.
    pub(super) async fn record_releasing(
        &self,
        id: &SpaceId,
    ) -> std::result::Result<Claim, String> {
        let space = id.clone();
        let recorded = self
            .claims
            .try_take_recorded(release_step(id), move |tx, claim| {
                records::change(tx, &space, Event::Releasing)?;
                records::claim(tx, &space, claim).map(Some)
            });
        match recorded.await {
            Ok(Some((claim, ()))) => Ok(claim),
            Ok(None) => Err("another step of its hand-over runs".to_owned()),
            Err(error) => Err(format!(
                "this machine could not record its release: {error:#}"
            )),
        }
    }

    /// Record what `event` does to the hand-over of the space `id`, which
    /// goes on whether or not the record took.
    pub(super) async fn record_handing(&self, id: &SpaceId, event: Event) {
        let space = id.clone();
        let recorded = self
            .store
            .write(move |tx| records::change(tx, &space, event));
        if let Err(error) = recorded.await {
            log!("hub: could not record the hand-over of space {id}: {error:#}");
        }
    }

    /// The spaces a hand-over sent or sends, whose packages a sleep's or a
    /// shutdown's announcement leaves to it; none when unreadable.
    pub(in crate::packages) async fn handed_spaces(&self) -> HashSet<SpaceId> {
        let gone = self
            .store
            .read(|tx| records::spaces(tx, decide::gone))
            .await;
        gone.unwrap_or_else(|error| {
            log!("hub: could not read the spaces handed over: {error:#}");
            HashSet::new()
        })
    }

    /// The spaces a hand-over may have sent to other machines, which a later
    /// one leaves out until this machine is back; none when unreadable.
    pub(super) async fn went_spaces(&self) -> HashSet<SpaceId> {
        let went = self
            .store
            .read(|tx| records::spaces(tx, decide::went))
            .await;
        went.unwrap_or_else(|error| {
            log!("hub: could not read the spaces handed over: {error:#}");
            HashSet::new()
        })
    }
}

/// Forget what would start the agent of the space `id` here: the restores
/// of its stopped agents, and the launch waiting to start it, which this
/// machine sets aside. A resume of the space brings both back.
async fn forget_starts(daemon: &dyn Daemon, id: &SpaceId) -> anyhow::Result<()> {
    daemon.agents().cancel_restores(id).await?;
    daemon.agents().set_launch_aside(id).await
}

/// End `releasing`, the claim on the release of the space `id`, once its
/// outcome is recorded.
pub(super) async fn end_release(releasing: Claim, id: &SpaceId) {
    if let Err(error) = releasing.release().await {
        log!("hub: could not end the release of space {id}: {error:#}");
    }
}

/// The claim on a step of the release of the space `id`: telling the hub
/// it leaves the space until its answer is recorded, or settling that
/// release once that answer never came.
pub(super) fn release_step(id: &SpaceId) -> Wanted {
    Wanted::exclusive(ClaimKind::OperationStep, [id.as_str()])
}
