//! Continuing each space a machine released to the hub on the machine the
//! hub chose, from the step its hand-over records, so a restart of the hub
//! resumes it.
use std::{sync::Arc, time::Duration};

use anyhow::{Result, anyhow};
use shoal_daemon_base::{
    alerts::About,
    claims::{ClaimKind, Wanted},
};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::AlertKind,
    hub::{
        link::{Call, Reply},
        packages::Departure,
    },
};
use shoal_schedule::placement::snapshot::Request;
use shoal_store::records::Json;

use super::{
    decide::{self, Event, Standing, Step},
    records::{self, HandoverState, Recorded},
};
use crate::{Hub, daemon::Daemon, kept_messages, log, packages::kept, session::unexpected};

/// What carrying a hand-over on does once the call that asked a machine to
/// continue its space ended.
enum Next {
    /// Read the hand-over again, which the call moved on, or which the
    /// machine's report did before its answer came.
    Read,
    /// Ask again once the hand-overs change, as the machine claimed the
    /// space without answering.
    AskAgain,
    /// Stop, as the space stays where it is or the record failed.
    Stop,
}

/// The claim on a step of the hand-over of `space` from `from`. It names
/// the hub's record of it apart from the hand-over the machine `from`
/// records of its own, whose steps hold the space's claim, so the hub's own
/// machine, which runs both in one daemon, never holds one off the other.
fn step_of(from: &MemberId, space: &SpaceId) -> Wanted {
    let subject = format!("hand-over of {space} from {from}");
    Wanted::exclusive(ClaimKind::OperationStep, [subject])
}

/// How long the hub waits for a machine to continue a space handed over,
/// which may clone its repository and set its worktree up first.
const CONTINUE_WITHIN: Duration = Duration::from_secs(30 * 60);

impl Hub {
    /// As the hub: continue each space released to it that no task of this
    /// daemon run carries on, as each is released and once as the daemon
    /// starts, until it stops. A machine that is no hub records none.
    pub(crate) async fn keep_continuing(self: &Arc<Self>, daemon: &Arc<dyn Daemon>) {
        let mut changes = self.handovers.watch();
        loop {
            if let Err(error) = self.continue_released(daemon).await {
                log!("hub: could not continue the spaces handed over: {error:#}");
            }
            if changes.changed().await.is_err() {
                return;
            }
        }
    }

    /// Start continuing, in the background, each space released to the hub
    /// whose step no claim carries out. A chat waits for the workspace it
    /// follows, whose hand-over moves it on.
    async fn continue_released(self: &Arc<Self>, daemon: &Arc<dyn Daemon>) -> Result<()> {
        let unclaimed = self.store.read(|db| records::all(db)).await?.into_iter();
        let waiting = unclaimed
            .filter(|recorded| !recorded.claimed && decide::carried_on(&recorded.standing));
        for recorded in waiting {
            let space = recorded.standing.handover.space.clone();
            let wanted = step_of(&recorded.from, &space);
            let id = recorded.id;
            let claimed = (self.claims)
                .try_take_recorded(wanted, move |tx, claim| {
                    records::claim(tx, id, claim).map(Some)
                })
                .await?;
            let Some((claim, ())) = claimed else {
                continue;
            };
            let (hub, daemon, from) = (self.clone(), daemon.clone(), recorded.from);
            tokio::spawn(async move {
                hub.continue_handover(&*daemon, &from, &space).await;
                drop(claim);
            });
        }
        Ok(())
    }

    /// Carry the hand-over of `space` from `from` on from the step it
    /// records until another machine has it, which `from` then retires, or
    /// it stays on `from`. A machine that claimed it without answering is
    /// asked again as the hand-overs change, as once its link serves calls
    /// again or its report lists the space, while this keeps the step's
    /// claim.
    async fn continue_handover(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        from: &MemberId,
        space: &SpaceId,
    ) {
        let mut changes = self.handovers.watch();
        loop {
            let recorded = match self.handover(from, space).await {
                Ok(Some(recorded)) => recorded,
                Ok(None) => return,
                Err(error) => {
                    return log!("hub: could not read the hand-over of space {space}: {error:#}");
                }
            };
            let Standing { state, handover } = recorded.standing;
            match (state, handover.to) {
                (HandoverState::Released, placed) => {
                    let Some(to) = self.machine_for(daemon, (from, space), placed).await else {
                        return;
                    };
                    let chosen = self.record_handover((from, space), Event::Continue { to });
                    if let Err(error) = chosen.await {
                        return log!(
                            "hub: could not record where space {space} continues: {error:#}"
                        );
                    }
                }
                (HandoverState::Continuing | HandoverState::Importing, Some(to)) => {
                    let claimed = state == HandoverState::Importing;
                    match self
                        .continue_on(daemon, (from, space), (&to, claimed))
                        .await
                    {
                        Next::Read => {}
                        Next::AskAgain => {
                            if changes.changed().await.is_err() {
                                return;
                            }
                        }
                        Next::Stop => return,
                    }
                }
                (HandoverState::Claimed, _) => {
                    return self.retire_after_continuing(daemon, from).await;
                }
                _ => return,
            }
        }
    }

    /// The hand-over of `space` from `from`, as the store records it.
    async fn handover(&self, from: &MemberId, space: &SpaceId) -> Result<Option<Recorded>> {
        let (from, space) = (from.clone(), space.clone());
        (self.store)
            .read(move |tx| records::of_space(tx, &from, &space))
            .await
    }

    /// The machine that continues the space `space`, which `from` released:
    /// the one the hub `placed` it on, or for a space the hub keeps, the
    /// first that placement chooses.
    async fn machine_for(
        &self,
        daemon: &dyn Daemon,
        (from, space): (&MemberId, &SpaceId),
        placed: Option<MemberId>,
    ) -> Option<MemberId> {
        match placed {
            Some(placed) => Some(placed),
            None => self.place_when_room(daemon, (from, space)).await,
        }
    }

    /// The machine placement chooses for the space `space`, which `from`
    /// released and the hub keeps since no machine could take it, placing
    /// it again as each machine reports its capacity. None once its machine
    /// is back, which keeps it, or another took it over.
    async fn place_when_room(
        &self,
        daemon: &dyn Daemon,
        (from, space): (&MemberId, &SpaceId),
    ) -> Option<MemberId> {
        let start = match self.kept_start(space).await {
            Ok(start) => start,
            Err(error) => {
                log!("hub: space {space}, which it keeps, has no start to place it by: {error:#}");
                return None;
            }
        };
        let (mut reported, mut changes) = (self.capacities.watch(), self.handovers.watch());
        loop {
            match self.handover(from, space).await {
                Ok(Some(kept)) if kept.standing.state == HandoverState::Released => {}
                Ok(Some(_)) => {
                    log!("hub: space {space}, which it kept, was taken over elsewhere");
                    return None;
                }
                // Its machine is back, which the user heard of.
                Ok(None) => return None,
                Err(error) => {
                    log!("hub: could not read the hand-over of space {space}: {error:#}");
                    return None;
                }
            }
            match self.place_elsewhere(daemon, from, start.clone()).await {
                Ok(Some(decision)) => return Some(decision.machine),
                Ok(None) => {}
                Err(error) => log!("hub: could not place space {space}, which it keeps: {error:#}"),
            }
            let changed = tokio::select! {
                changed = reported.changed() => changed,
                changed = changes.changed() => changed,
            };
            changed.ok()?;
        }
    }

    /// The start its agent would make that the hub keeps with the package
    /// of `space`.
    async fn kept_start(&self, space: &SpaceId) -> Result<Request> {
        let id = space.clone();
        let kept = self.store.read(move |tx| kept::of_space(tx, &id)).await?;
        let start = kept.and_then(|kept| kept.package.start);
        let start = start.ok_or_else(|| anyhow!("the hub keeps no start with its package"))?;
        kept_messages::read(Json::new(start))
    }

    /// Have the machine `to` continue the space `space`, which the machine
    /// `from` handed over and which `to` `claimed` already or not, and
    /// record how the call ended. When `to` does not, the space stays on
    /// `from` and the user hears of it.
    async fn continue_on(
        &self,
        daemon: &dyn Daemon,
        (from, space): (&MemberId, &SpaceId),
        (to, claimed): (&MemberId, bool),
    ) -> Next {
        let departure = Departure::HandedOver;
        let continued = self
            .ask_to_continue(daemon, space, (from, to), (departure, claimed))
            .await;
        let answered = continued.is_ok();
        let recorded = self.record_handover((from, space), Event::Continued { answered });
        match (recorded.await, continued) {
            (Ok(Step::Finish), continued) => {
                let error = continued
                    .err()
                    .unwrap_or_else(|| anyhow!("it did not answer"));
                self.tell_not_continued(daemon, (from, space), to, &error)
                    .await;
                Next::Stop
            }
            (Ok(Step::Unchanged), Err(error)) => {
                log!("hub: machine {to} claimed space {space} without answering: {error:#}");
                Next::AskAgain
            }
            (Ok(_), _) => Next::Read,
            (Err(error), _) => {
                log!("hub: could not record where space {space} went: {error:#}");
                Next::Stop
            }
        }
    }

    /// Tell the user that the space `space`, which `from` handed over, did
    /// not continue on `to`, failing with `error`, so it stays on `from`.
    async fn tell_not_continued(
        &self,
        daemon: &dyn Daemon,
        (from, space): (&MemberId, &SpaceId),
        to: &MemberId,
        error: &anyhow::Error,
    ) {
        log!("hub: space {space} handed over did not continue: {error:#}");
        let departure = Departure::HandedOver;
        let message = (self.failed_message(daemon, space, (from, to), departure, error)).await;
        let about = About::named(None);
        (self.notify(daemon, about, AlertKind::HandoverFailed, message)).await;
    }

    /// Have `from`, which a space it handed over left, retire the spaces
    /// taken over from it, unless it is still leaving: here for the hub's
    /// own machine, else over its link.
    async fn retire_after_continuing(self: &Arc<Self>, daemon: &dyn Daemon, from: &MemberId) {
        match self.own_member().await {
            Ok(own) if &own == from && !self.is_leaving(from).await => {
                self.retire_own(daemon, from).await;
            }
            Ok(own) if &own == from => {}
            _ => self.retire_while_staying(from).await,
        }
    }

    /// Ask the machine `to` to continue the space `id`, which leaves the
    /// machine `from` for `departure` and which `to` `claimed` already or
    /// not, answering the call here for the hub's own.
    pub(in crate::packages) async fn ask_to_continue(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (from, to): (&MemberId, &MemberId),
        (departure, claimed): (Departure, bool),
    ) -> Result<()> {
        let from = self.hub_machine(daemon, from).await?.name;
        let call = Call::Continue {
            space: id.clone(),
            from,
            departure,
            claimed,
        };
        let reply = if to == &self.own_member().await? {
            self.answer_hub_call(daemon, call).await?
        } else {
            let calls =
                (self.links.calls(to)).ok_or_else(|| anyhow!("it is no longer connected"))?;
            calls.call_within(call, CONTINUE_WITHIN).await?
        };
        match reply {
            Reply::Delivered => Ok(()),
            reply => Err(unexpected(reply)),
        }
    }
}
