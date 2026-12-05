//! Taking a machine's hand-over on the hub: each space's final package,
//! the placement the hub writes back, and the machine's release of the
//! space.
use std::sync::Arc;

use crate::follow_ups::FollowUps;
use anyhow::{Result, anyhow};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{packages::Destination, placement::Decision};
use shoal_schedule::placement::snapshot::Request;
use shoal_store::Write;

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
            let Continuation { start, within } = sent.continuation.clone();
            let (kept, operation) = hub.take_package(sent, up).await;
            let placed = match kept {
                Ok(()) => {
                    let leaving = (within.as_ref(), start);
                    hub.destination(&*daemon, &from, leaving).await
                }
                Err(error) => Err(error),
            };
            // Placed before the machine reads it, which may release it at once.
            let placed = match placed {
                Ok(Some(destination)) => {
                    let placing = (&from, &space);
                    (hub.record_placed(placing, within.as_ref(), &destination))
                        .await
                        .map(|()| Some(destination))
                }
                placed => placed,
            };
            if answer(out, placed).await.is_none() {
                hub.hear_handover(&from, &space, Event::Unanswered).await;
            }
            drop(operation);
        });
        Ok(())
    }

    /// Where a space that leaves the machine `from` for `start` goes: where
    /// the workspace `within` went, for a chat in its worktree, else where
    /// [`Self::place_elsewhere`] sends it, else the hub, which keeps it until
    /// a machine can take it. None for a space without a start, which stays.
    pub(in crate::packages) async fn destination(
        &self,
        daemon: &dyn Daemon,
        from: &MemberId,
        (within, start): (Option<&SpaceId>, Option<Request>),
    ) -> Result<Option<Destination>> {
        match (within, start) {
            (Some(workspace), _) => Ok(Some(self.placed_workspace(workspace, from).await?)),
            (None, Some(start)) => {
                let decision = self.place_elsewhere(daemon, from, start).await?;
                Ok(Some(Destination::of(decision)))
            }
            (None, None) => Ok(None),
        }
    }

    /// Where the hub sends the workspace `id` that `from` handed over,
    /// which a chat in its worktree follows.
    async fn placed_workspace(&self, id: &SpaceId, from: &MemberId) -> Result<Destination> {
        let (space, member) = (id.clone(), from.clone());
        let recorded = (self.store)
            .read(move |tx| records::of_space(tx, &member, &space))
            .await?;
        let destination = (recorded.map(|recorded| recorded.standing.handover.destination()))
            .transpose()?
            .flatten();
        destination.ok_or_else(|| {
            anyhow!("the hub placed no workspace {id} of this machine for the chat to follow")
        })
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

    /// Record that the hub sends the space `space`, which `from` handed over
    /// following the workspace `within`, where `destination` says.
    pub(in crate::packages) async fn record_placed(
        &self,
        (from, space): (&MemberId, &SpaceId),
        within: Option<&SpaceId>,
        destination: &Destination,
    ) -> Result<()> {
        let handover = Handover::placed(space, within, destination)?;
        let (from, space) = (from.clone(), space.clone());
        let placed = Event::Placed { handover };
        let (_, follow_ups) = (self.store)
            .write(move |tx| records::change(tx, (&from, &space), placed))
            .await?;
        self.follow_up(follow_ups);
        Ok(())
    }

    /// As the hub: take `member`'s word that it leaves the space `id` where
    /// the hub placed it, for the hub to continue it there after the
    /// workspace a chat follows; refused unless the hub placed it for
    /// `member` and took the release of that workspace.
    pub(crate) async fn hear_release(&self, member: &MemberId, id: &SpaceId) -> Result<()> {
        let (member, id) = (member.clone(), id.clone());
        let follow_ups = (self.store)
            .write(move |tx| record_release(tx, &member, &id))
            .await?;
        self.follow_up(follow_ups);
        Ok(())
    }
}

/// Record that `from` releases the space `id`, after the workspace a chat
/// follows, as the store records that workspace's hand-over.
fn record_release(tx: &Write<'_>, from: &MemberId, id: &SpaceId) -> Result<FollowUps> {
    let recorded = records::of_space(tx, from, id)?;
    let within = recorded.and_then(|recorded| recorded.standing.handover.within);
    let workspace = match within {
        Some(workspace) => records::of_space(tx, from, &workspace)?,
        None => None,
    };
    let workspace = workspace.map(|workspace| workspace.standing.state);
    let (_, released) = records::change(tx, (from, id), Event::Released { workspace })?;
    Ok(released.and(records::follow_workspace(tx, from, id)?))
}

/// Write on `out` where a space handed over goes, as `placed` says, and
/// end it, with why not when `placed` failed; the destination, once written.
async fn answer(mut out: Outgoing, placed: Result<Option<Destination>>) -> Option<Destination> {
    let destination = match placed {
        Ok(destination) => destination,
        Err(error) => {
            out.end(Some(format!("{error:#}"))).await;
            return None;
        }
    };
    let written = async {
        let json = serde_json::to_vec(&destination)?;
        out.write(&json).await
    };
    match written.await {
        Ok(()) => {
            out.end(None).await;
            destination
        }
        Err(error) => {
            log!("hub: could not answer a hand-over: {error:#}");
            out.end(Some(format!("{error:#}"))).await;
            None
        }
    }
}
