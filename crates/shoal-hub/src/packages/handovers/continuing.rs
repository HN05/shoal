//! Each hand-over continues from the step it records, so a restart of the
//! hub resumes it.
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
        packages::{Departure, PackageStart},
        placement::Placing,
    },
};

use super::{
    decide::{self, Event, Standing, Step},
    records::{self, HandoverState, Recorded},
};
use crate::{
    Hub, daemon::Daemon, kept_messages, log, packages::kept, pool::imports::Continued,
    session::unexpected,
};

enum Chosen {
    On(MemberId),
    Moved,
    Stop,
}

enum Next {
    Read,
    AskAgain,
    Stop,
}

/// Names the hub's record of it apart from the hand-over the machine `from`
/// records of its own, whose steps hold the space's claim, so the hub's own
/// machine, which runs both in one daemon, never holds one off the other.
fn step_of(from: &MemberId, space: &SpaceId) -> Wanted {
    let subject = format!("hand-over of {space} from {from}");
    Wanted::exclusive(ClaimKind::OperationStep, [subject])
}

/// The machine may clone its repository and set its worktree up first.
const CONTINUE_WITHIN: Duration = Duration::from_secs(30 * 60);

impl Hub {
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

    async fn continue_released(self: &Arc<Self>, daemon: &Arc<dyn Daemon>) -> Result<()> {
        let unclaimed = records::all(&self.store.state())?.into_iter();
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

    /// A machine that claimed it without answering is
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
            let departure = handover.departure();
            match (state, handover.to) {
                (HandoverState::Released, placed) => {
                    let to = match self.machine_for(daemon, (from, space), placed).await {
                        Chosen::On(to) => to,
                        Chosen::Moved => continue,
                        Chosen::Stop => return,
                    };
                    let chosen = self.record_handover((from, space), Event::Continue { to });
                    if let Err(error) = chosen.await {
                        return log!(
                            "hub: could not record where space {space} continues: {error:#}"
                        );
                    }
                }
                (HandoverState::Continuing | HandoverState::Importing, Some(to)) => {
                    let asked = (&to, state == HandoverState::Importing);
                    match self
                        .continue_on(daemon, (from, space), asked, departure)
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
                (HandoverState::Claimed, to) => {
                    if let (Departure::WentDark, Some(to)) = (departure, to) {
                        self.took_over(daemon, space, (from, &to)).await;
                    }
                    return self.retire_after_continuing(daemon, from).await;
                }
                _ => return,
            }
        }
    }

    async fn handover(&self, from: &MemberId, space: &SpaceId) -> Result<Option<Recorded>> {
        records::of_space(&self.store.state(), from, space)
    }

    async fn machine_for(
        &self,
        daemon: &dyn Daemon,
        (from, space): (&MemberId, &SpaceId),
        placed: Option<MemberId>,
    ) -> Chosen {
        match placed {
            Some(placed) => Chosen::On(placed),
            None => self.place_when_room(daemon, (from, space)).await,
        }
    }

    async fn place_when_room(
        &self,
        daemon: &dyn Daemon,
        (from, space): (&MemberId, &SpaceId),
    ) -> Chosen {
        let start = match self.kept_start(space).await {
            Ok(start) => start,
            Err(error) => {
                log!("hub: space {space}, which it keeps, has no start to place it by: {error:#}");
                return Chosen::Stop;
            }
        };
        let (mut reported, mut changes) = (self.capacities.watch(), self.handovers.watch());
        loop {
            match self.handover(from, space).await {
                Ok(Some(kept)) if kept.standing.state == HandoverState::Released => {}
                Ok(Some(kept)) if decide::continues(&kept.standing) => return Chosen::Moved,
                Ok(Some(_)) => {
                    log!("hub: space {space}, which it kept, was taken over elsewhere");
                    return Chosen::Stop;
                }
                // Its machine is back, which the user heard of.
                Ok(None) => return Chosen::Stop,
                Err(error) => {
                    log!("hub: could not read the hand-over of space {space}: {error:#}");
                    return Chosen::Stop;
                }
            }
            match self.place_or_pool(daemon, (from, space), &start).await {
                Ok(Some(to)) => return Chosen::On(to),
                Ok(None) => {}
                Err(error) => log!("hub: could not place space {space}, which it keeps: {error:#}"),
            }
            let changed = tokio::select! {
                changed = reported.changed() => changed,
                changed = changes.changed() => changed,
            };
            if changed.is_err() {
                return Chosen::Stop;
            }
        }
    }

    /// The machine the space `space`, which `from` released for `start`,
    /// continues on now: none while its task waits in the pool, which this
    /// keeps there, or while no machine can take it.
    async fn place_or_pool(
        &self,
        daemon: &dyn Daemon,
        (from, space): (&MemberId, &SpaceId),
        start: &PackageStart,
    ) -> Result<Option<MemberId>> {
        if self.pools(space) {
            return Ok(None);
        }
        match self.place_elsewhere(daemon, (from, space), start).await? {
            Some(Placing::Machine(decision)) => Ok(Some(decision.machine)),
            Some(Placing::Pool(_)) => {
                self.pool_handover((from, space), start).await?;
                Ok(None)
            }
            None => Ok(None),
        }
    }

    async fn kept_start(&self, space: &SpaceId) -> Result<PackageStart> {
        let kept = kept::of_space(&self.store.state(), space)?;
        let start = kept.and_then(|kept| kept.package.start);
        let start = start.ok_or_else(|| anyhow!("the hub keeps no start with its package"))?;
        kept_messages::take(&start)
    }

    async fn continue_on(
        &self,
        daemon: &dyn Daemon,
        (from, space): (&MemberId, &SpaceId),
        (to, claimed): (&MemberId, bool),
        departure: Departure,
    ) -> Next {
        let continued = self
            .ask_to_continue(daemon, space, (from, to), (departure, claimed))
            .await;
        let event = match &continued {
            Ok(Continued::NoRoom) => Event::Refused,
            Ok(Continued::Here) => Event::Continued { answered: true },
            Err(_) => Event::Continued { answered: false },
        };
        let recorded = self.record_handover((from, space), event);
        match (recorded.await, continued) {
            (Ok(Step::Finish), continued) => {
                let error = continued
                    .err()
                    .unwrap_or_else(|| anyhow!("it did not answer"));
                self.tell_not_continued(daemon, (from, space), (to, departure), &error)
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

    async fn tell_not_continued(
        &self,
        daemon: &dyn Daemon,
        (from, space): (&MemberId, &SpaceId),
        (to, departure): (&MemberId, Departure),
        error: &anyhow::Error,
    ) {
        log!("hub: space {space} that left machine {from} did not continue: {error:#}");
        let message = (self.failed_message(space, (from, to), departure, error)).await;
        let about = About::named(None);
        (self.notify(daemon, about, AlertKind::HandoverFailed, message)).await;
    }

    async fn retire_after_continuing(self: &Arc<Self>, daemon: &dyn Daemon, from: &MemberId) {
        match self.own_member().await {
            Ok(own) if &own == from => self.retire_own_while_staying(daemon, from).await,
            _ => self.retire_while_staying(from).await,
        }
    }

    pub(in crate::packages) async fn ask_to_continue(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (from, to): (&MemberId, &MemberId),
        (departure, claimed): (Departure, bool),
    ) -> Result<Continued> {
        let from = self.hub_machine(from).await?.name;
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
                (self.link_to(to).await).ok_or_else(|| anyhow!("it is no longer connected"))?;
            calls.call_within(call, CONTINUE_WITHIN).await?
        };
        match reply {
            Reply::Delivered => Ok(Continued::Here),
            Reply::NoRoom => Ok(Continued::NoRoom),
            reply => Err(unexpected(reply)),
        }
    }
}
