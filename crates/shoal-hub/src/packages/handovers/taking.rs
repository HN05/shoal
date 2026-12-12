//! Taking a machine's hand-over on the hub: each space's final package,
//! the placement the hub writes back, and the machine's release of the
//! space.
use std::sync::Arc;

use anyhow::Result;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    hub::{
        packages::{Destination, HandoverId, HandoverPlacement, PackageStart},
        placement::Decision,
    },
    placement::snapshot::Request,
};
use shoal_store::operations::OperationId;

use super::decide::Event;
use super::records::{self, Handover};
use crate::packages::{Continuation, Sent};
use crate::{
    Hub,
    daemon::Daemon,
    log,
    streams::{Answering, Outgoing},
};

impl Hub {
    /// Take the final package `sent` that a machine shutting down writes up the
    /// call's duplex stream `answering`, and keep it as [`Self::keep_package`] does. Then
    /// send its space where [`Self::destination`] says. Writes the destination
    /// on this side of the stream and ends it, for the machine to leave the
    /// space there. Refused at once as `keep_package` refuses.
    pub(crate) async fn take_handover(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        sent: Sent,
        answering: Answering,
    ) -> Result<()> {
        let (out, up) = self.accept_package(&**daemon, &sent, answering).await?;
        self.record_leaving(&sent.member, true).await?;
        let (hub, daemon) = (self.clone(), daemon.clone());
        tokio::spawn(async move {
            let (space, from) = (sent.space.clone(), sent.member.clone());
            let Continuation { start } = sent.continuation.clone();
            let (kept, operation) = hub.take_package(sent, up).await;
            let placed = match kept {
                Ok(()) => hub.place_handover(&*daemon, (&from, &space), start).await,
                Err(error) => Err(error),
            };
            if answer(out, placed).await.is_none() {
                hub.hear_handover(&from, &space, Event::Unanswered).await;
            }
            drop(operation);
        });
        Ok(())
    }

    /// Place the space `space`, which `from` hands over, where
    /// [`Self::destination`] sends it for `start`, and record that
    /// placement before the machine reads it, which may release it at once.
    /// None for a space without a start, which stays.
    pub(in crate::packages) async fn place_handover(
        &self,
        daemon: &dyn Daemon,
        (from, space): (&MemberId, &SpaceId),
        start: Option<PackageStart>,
    ) -> Result<Option<HandoverPlacement>> {
        let Some(destination) = self.destination(daemon, from, start).await? else {
            return Ok(None);
        };
        let handover = self.record_placed((from, space), &destination).await?;
        Ok(Some(HandoverPlacement {
            handover,
            destination,
        }))
    }

    /// Where a space that leaves the machine `from` for `start` goes: where
    /// [`Self::place_elsewhere`] sends it, else the hub, which keeps it until
    /// a machine can take it. None for a space without a start, which stays.
    async fn destination(
        &self,
        daemon: &dyn Daemon,
        from: &MemberId,
        start: Option<PackageStart>,
    ) -> Result<Option<Destination>> {
        let Some(start) = start else {
            return Ok(None);
        };
        let decision = self.place_elsewhere(daemon, from, start.request).await?;
        Ok(Some(Destination::of(decision)))
    }

    /// Where a space that leaves the machine `from` goes for `start`, among
    /// the connected machines but `from`, the hub's own as the caller's.
    pub(in crate::packages) async fn place_elsewhere(
        &self,
        daemon: &dyn Daemon,
        from: &MemberId,
        mut start: Request,
    ) -> Result<Option<Decision>> {
        start.caller = self.own_member().await?;
        (self.place_among(daemon, start, |member| &member.id != from)).await
    }

    /// Record that the hub sends the space `space`, which `from` handed
    /// over, where `destination` says, and return the hand-over that
    /// placement records.
    pub(in crate::packages) async fn record_placed(
        &self,
        (from, space): (&MemberId, &SpaceId),
        destination: &Destination,
    ) -> Result<HandoverId> {
        let handover = Handover::placed(space, destination);
        let (from, space) = (from.clone(), space.clone());
        let (id, follow_ups) = (self.store)
            .write(move |tx| records::place(tx, (&from, &space), handover))
            .await?;
        self.follow_up(follow_ups);
        Ok(HandoverId(id.into()))
    }

    /// As the hub: take `member`'s word that it leaves the space `id` where
    /// the placement of the hand-over `handover` sends it, for the hub to
    /// continue it there; refused unless that placement still waits for
    /// `member`'s word.
    pub(crate) async fn hear_release(
        &self,
        member: &MemberId,
        id: &SpaceId,
        handover: HandoverId,
    ) -> Result<()> {
        let (member, id) = (member.clone(), id.clone());
        let released = Event::Released {
            handover: OperationId::from(handover.0),
        };
        let follow_ups = (self.store)
            .write(move |tx| Ok(records::change(tx, (&member, &id), released)?.1))
            .await?;
        self.follow_up(follow_ups);
        Ok(())
    }
}

/// Write on `out` where a space handed over goes, as `placed` says, and
/// end it, with why not when `placed` failed; the placement, once written.
async fn answer(
    mut out: Outgoing,
    placed: Result<Option<HandoverPlacement>>,
) -> Option<HandoverPlacement> {
    let placement = match placed {
        Ok(placement) => placement,
        Err(error) => {
            out.end(Some(format!("{error:#}"))).await;
            return None;
        }
    };
    let written = async {
        let json = serde_json::to_vec(&placement)?;
        out.write(&json).await
    };
    match written.await {
        Ok(()) => {
            out.end(None).await;
            placement
        }
        Err(error) => {
            log!("hub: could not answer a hand-over: {error:#}");
            out.end(Some(format!("{error:#}"))).await;
            None
        }
    }
}
