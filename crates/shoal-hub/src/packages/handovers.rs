//! The hub's side of a machine's hand-over as its user walks away or pauses
//! it: taking each space's final package, placing the space, and hearing
//! the machine release it or come back. The store records each space's
//! hand-over as one operation, which [`records`] holds.
use std::sync::Arc;

use anyhow::{Result, anyhow};
use shoal_daemon_base::alerts::About;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::AlertKind,
    hub::{
        packages::{Departure, Destination},
        placement::Decision,
    },
};
use shoal_schedule::placement::snapshot::Request;
use shoal_store::Write;
use tokio::sync::watch;

use super::{Continuation, Sent};
use crate::{
    Hub,
    daemon::Daemon,
    directory, log,
    members::{self, record::OpenLink},
    streams::{Outgoing, Streams},
};
use decide::{Event, Step};
pub(crate) use records::Handover;
use records::HandoverState;
#[cfg(test)]
pub(crate) use records::samples as handover_samples;

/// What wakes the work that waits on the hub's hand-overs, each time the
/// store records a change of one. The hand-overs themselves are in the
/// store.
#[derive(Default)]
pub(crate) struct Handovers {
    changes: watch::Sender<u64>,
}

impl Handovers {
    /// Changes each time a hand-over changes.
    pub(crate) fn watch(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// Wake what waits on the hand-overs, one of which changed.
    pub(crate) fn changed(&self) {
        self.changes.send_modify(|changes| *changes += 1);
    }
}

impl Hub {
    /// Take the final package `sent` that a machine shutting down writes up the
    /// duplex stream `stream`, and keep it as [`Self::keep_package`] does. Then
    /// send its space where [`Self::destination`] says. Writes the destination
    /// on this side of the stream and ends it, for the machine to leave the
    /// space there. Refused at once as `keep_package` refuses.
    pub(crate) async fn take_handover(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        sent: Sent,
        streams: (&Streams, u64),
    ) -> Result<()> {
        let (out, up) = self.accept_package(&**daemon, &sent, streams).await?;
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
    pub(super) async fn destination(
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
    pub(super) async fn place_elsewhere(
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
    pub(super) async fn record_placed(
        &self,
        (from, space): (&MemberId, &SpaceId),
        within: Option<&SpaceId>,
        destination: &Destination,
    ) -> Result<()> {
        let handover = Handover::placed(space, within, destination)?;
        let (from, space) = (from.clone(), space.clone());
        let placed = Event::Placed { handover };
        (self.store)
            .write(move |tx| records::change(tx, (&from, &space), placed).map(drop))
            .await?;
        self.handovers.changed();
        Ok(())
    }

    /// Record what `event` does to the hand-over of `space` from `from`,
    /// which nothing waits for, logging a failure.
    pub(super) async fn hear_handover(&self, from: &MemberId, space: &SpaceId, event: Event) {
        if let Err(error) = self.record_handover((from, space), event).await {
            log!("hub: could not record the hand-over of space {space}: {error:#}");
        }
    }

    /// Record what `event` does to the hand-over of `space` from `from`, and
    /// what it does.
    pub(super) async fn record_handover(
        &self,
        (from, space): (&MemberId, &SpaceId),
        event: Event,
    ) -> Result<Step> {
        let (from, space) = (from.clone(), space.clone());
        let step = (self.store)
            .write(move |tx| records::change(tx, (&from, &space), event))
            .await?;
        self.handovers.changed();
        Ok(step)
    }

    /// As the hub: take `member`'s word that it leaves the space `id` where
    /// the hub placed it, for the hub to continue it there after the
    /// workspace a chat follows; refused unless the hub placed it for
    /// `member` and took the release of that workspace.
    pub(crate) async fn hear_release(&self, member: &MemberId, id: &SpaceId) -> Result<()> {
        let (member, id) = (member.clone(), id.clone());
        (self.store)
            .write(move |tx| record_release(tx, &member, &id))
            .await?;
        self.handovers.changed();
        Ok(())
    }

    /// As the hub: those of the spaces `spaces` that `member` released
    /// without the hub's confirmation that are still its own, since the
    /// hub chose no other machine for them.
    pub(crate) async fn unchosen(
        &self,
        member: &MemberId,
        spaces: Vec<SpaceId>,
    ) -> Result<Vec<SpaceId>> {
        let member = member.clone();
        (self.store)
            .read(move |tx| {
                let mut unchosen = Vec::new();
                for space in spaces {
                    let recorded = records::of_space(tx, &member, &space)?;
                    let standing = recorded.as_ref().map(|recorded| &recorded.standing);
                    let listed_here = directory::owner(tx, &space)?.as_ref() == Some(&member);
                    if decide::unchosen(standing, listed_here) {
                        unchosen.push(space);
                    }
                }
                Ok(unchosen)
            })
            .await
    }

    /// As the hub: hear from `member` that it stays after all, as once its
    /// shutdown was cancelled or its user came back. It is not dark, and
    /// retires the spaces taken over from it now and each one claimed
    /// later.
    pub(crate) async fn hear_stay(self: &Arc<Self>, daemon: &dyn Daemon, member: &MemberId) {
        self.hear_back(member).await;
        if let Err(error) = self.record_back(daemon, member, None).await {
            log!("hub: could not record that machine {member} stays: {error:#}");
        }
        self.retire_while_staying(member).await;
    }

    /// Record that `member` is back, its `link` opened or it stays after
    /// all: it is no longer leaving, and keeps each space it handed over
    /// that the hub chose no machine for, which the user hears of for a
    /// space the hub kept.
    pub(crate) async fn record_back(
        &self,
        daemon: &dyn Daemon,
        member: &MemberId,
        link: Option<OpenLink>,
    ) -> Result<()> {
        let id = member.clone();
        let stay = (self.store)
            .write(move |tx| {
                match link {
                    Some(link) => members::links::opened(tx, &id, link)?,
                    None => members::links::set_leaving(tx, &id, false)?,
                }
                keep_spaces(tx, &id)
            })
            .await?;
        self.handovers.changed();
        for space in stay {
            self.tell_kept_space_stays(daemon, &space, member).await;
        }
        Ok(())
    }

    /// Record whether `member` is leaving: it hands its spaces over, or it
    /// stays after all.
    pub(super) async fn record_leaving(&self, member: &MemberId, leaving: bool) -> Result<()> {
        let member = member.clone();
        (self.store)
            .write(move |tx| members::links::set_leaving(tx, &member, leaving))
            .await
    }

    /// Whether `member` is leaving; so when the store cannot tell, which
    /// retires nothing early.
    pub(super) async fn is_leaving(&self, member: &MemberId) -> bool {
        let id = member.clone();
        let leaving = self
            .store
            .read(move |tx| members::links::is_leaving(tx, &id));
        leaving.await.unwrap_or_else(|error| {
            log!("hub: could not read whether machine {member} is leaving: {error:#}");
            true
        })
    }

    /// Have `member` retire the spaces taken over from it now. While a
    /// hand-over of it is under way or its link is down, it retires them once
    /// its link opens.
    pub(super) async fn retire_while_staying(self: &Arc<Self>, member: &MemberId) {
        if self.is_leaving(member).await {
            return;
        }
        if let Some(calls) = self.links.calls(member) {
            tokio::spawn((self.clone()).retire_taken_over(member.clone(), calls));
        }
    }

    /// Tell the user that the space `id`, which the hub kept for want of a
    /// machine, stays on `from`, which is back.
    async fn tell_kept_space_stays(&self, daemon: &dyn Daemon, id: &SpaceId, from: &MemberId) {
        let from = self.member_name(daemon, from).await;
        let space = self.shown_space(id).await;
        let message = format!(
            "Space {space}, which machine {from} handed over, waited on the hub for a machine that can launch its agent; {from} is back, where shoal resume {space} continues it"
        );
        let about = About::named(None);
        (self.notify(daemon, about, AlertKind::HandoverFailed, message)).await;
    }

    /// What the user reads of the space `id`, which left the machine
    /// `from` for `departure` and did not continue on the machine `to`,
    /// failing with `error`.
    pub(super) async fn failed_message(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (from, to): (&MemberId, &MemberId),
        departure: Departure,
        error: &anyhow::Error,
    ) -> String {
        let to = self.member_name(daemon, to).await;
        let from = self.member_name(daemon, from).await;
        let space = self.shown_space(id).await;
        let (left, back) = match departure {
            Departure::HandedOver => (
                format!("which machine {from} handed over"),
                format!("where shoal resume {space} continues it once that machine is back"),
            ),
            Departure::WentDark => (
                format!("which the hub took over from machine {from} while it was away"),
                "where it goes on once that machine is back".to_owned(),
            ),
        };
        format!(
            "Space {space}, {left}, did not continue on machine {to}: {error:#}; it stays on {from}, {back}, while shoal restore {space} takes it over from the hub's package meanwhile"
        )
    }

    /// The name of the machine `member`, its ID where the hub lists none.
    pub(crate) async fn member_name(&self, daemon: &dyn Daemon, member: &MemberId) -> String {
        match self.hub_machine(daemon, member).await {
            Ok(machine) => machine.name,
            Err(_) => member.to_string(),
        }
    }
}

/// Record that `from` releases the space `id`, after the workspace a chat
/// follows, as the store records that workspace's hand-over.
fn record_release(tx: &Write<'_>, from: &MemberId, id: &SpaceId) -> Result<()> {
    let recorded = records::of_space(tx, from, id)?;
    let within = recorded.and_then(|recorded| recorded.standing.handover.within);
    let workspace = match within {
        Some(workspace) => records::of_space(tx, from, &workspace)?,
        None => None,
    };
    let workspace = workspace.map(|workspace| workspace.standing.state);
    records::change(tx, (from, id), Event::Released { workspace }).map(drop)
}

/// Record that `member` is back for each of its hand-overs, and return the
/// spaces the hub kept for want of a machine that stay on it.
fn keep_spaces(tx: &Write<'_>, member: &MemberId) -> Result<Vec<SpaceId>> {
    let mut stay = Vec::new();
    for recorded in records::of_member(tx, member)? {
        let space = recorded.standing.handover.space.clone();
        let step = records::change(tx, (member, &space), Event::Back)?;
        if step == Step::Finish && recorded.standing.state == HandoverState::Released {
            stay.push(space);
        }
    }
    Ok(stay)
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

pub(crate) mod claims;
mod continuing;
pub(crate) mod decide;
pub(crate) mod records;
#[cfg(test)]
mod tests;
