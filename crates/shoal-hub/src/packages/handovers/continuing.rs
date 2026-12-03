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
use tokio::sync::watch;

use super::{
    decide::{Event, Standing, Step, Went, workspace_went},
    records::{self, HandoverState, Recorded},
};
use crate::{
    Hub, daemon::Daemon, directory, kept_messages, log, packages::kept, session::unexpected,
};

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
    /// whose step no claim carries out.
    async fn continue_released(self: &Arc<Self>, daemon: &Arc<dyn Daemon>) -> Result<()> {
        let unclaimed = self.store.read(records::all).await?.into_iter();
        let waiting = unclaimed.filter(|recorded| {
            let state = recorded.standing.state;
            !recorded.claimed
                && matches!(state, HandoverState::Released | HandoverState::Continuing)
        });
        for recorded in waiting {
            let space = recorded.standing.handover.space.clone();
            let wanted = Wanted::exclusive(ClaimKind::OperationStep, [space.as_str()]);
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
    /// records until another machine continues it, or it stays on `from`.
    /// A machine that claimed it without answering is asked again as the
    /// hand-overs change, as once its link serves calls again, while this
    /// keeps the step's claim.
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
            let to = recorded.standing.handover.to.clone();
            match (recorded.standing.state, to) {
                (HandoverState::Released, _) => {
                    let Some(to) = self.machine_to_continue(daemon, &recorded).await else {
                        return;
                    };
                    let chosen = self.record_handover((from, space), Event::Continue { to });
                    if let Err(error) = chosen.await {
                        return log!(
                            "hub: could not record where space {space} continues: {error:#}"
                        );
                    }
                }
                (HandoverState::Continuing, Some(to)) => {
                    if self.continue_on(daemon, (from, space), &to).await {
                        self.await_report(daemon, (from, space), &to, &mut changes)
                            .await;
                    }
                    return;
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

    /// The machine that continues the space `recorded` released: the one
    /// the hub placed it on, the one the workspace a chat follows went to,
    /// or for a space the hub keeps, the first that placement chooses. None
    /// once it stays on the machine it left.
    async fn machine_to_continue(
        &self,
        daemon: &dyn Daemon,
        recorded: &Recorded,
    ) -> Option<MemberId> {
        let handover = &recorded.standing.handover;
        match (&handover.within, &handover.to) {
            (Some(workspace), _) => self.where_workspace_went(recorded, workspace).await,
            (None, Some(to)) => Some(to.clone()),
            (None, None) => self.place_when_room(daemon, recorded).await,
        }
    }

    /// The machine that the workspace a chat follows, which `recorded`
    /// released, went to, once that machine reopened it: the one whose
    /// claim the workspace's hand-over records, once the directory lists the
    /// workspace there, which the import reports once it reopened it; or,
    /// once that hand-over ended, the one the directory lists it under.
    /// None once the workspace stayed, and so does the chat.
    async fn where_workspace_went(
        &self,
        recorded: &Recorded,
        workspace: &SpaceId,
    ) -> Option<MemberId> {
        let (from, space) = (&recorded.from, &recorded.standing.handover.space);
        let mut changes = self.handovers.watch();
        loop {
            let (handed, owner) = match self.handover_and_owner(from, workspace).await {
                Ok(read) => read,
                Err(error) => {
                    log!("hub: could not read where workspace {workspace} went: {error:#}");
                    return None;
                }
            };
            match workspace_went(handed.as_ref(), owner, from) {
                Went::To(to) => return Some(to),
                Went::Stayed => {
                    self.hear_handover(from, space, Event::Failed).await;
                    return None;
                }
                Went::Pending => changes.changed().await.ok()?,
            }
        }
    }

    /// The hand-over of `workspace` from `from`, with the machine the
    /// directory lists it under, read together.
    async fn handover_and_owner(
        &self,
        from: &MemberId,
        workspace: &SpaceId,
    ) -> Result<(Option<Standing>, Option<MemberId>)> {
        let (from, workspace) = (from.clone(), workspace.clone());
        (self.store)
            .read(move |tx| {
                let handed = records::of_space(tx, &from, &workspace)?;
                let owner = directory::owner(tx, &workspace)?;
                Ok((handed.map(|handed| handed.standing), owner))
            })
            .await
    }

    /// The machine placement chooses for the space `recorded` released,
    /// which the hub keeps since no machine could take it, placing it again
    /// as each machine reports its capacity. None once its machine is back,
    /// which keeps it, or another took it over.
    async fn place_when_room(&self, daemon: &dyn Daemon, recorded: &Recorded) -> Option<MemberId> {
        let (from, space) = (&recorded.from, &recorded.standing.handover.space);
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
    /// `from` handed over. When it does not, the space stays on `from` and
    /// the user hears of it. When it does while `from` stays, `from`
    /// retires its copy. Returns whether `to` claimed it without answering,
    /// so the hub asks it again.
    async fn continue_on(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        (from, space): (&MemberId, &SpaceId),
        to: &MemberId,
    ) -> bool {
        let departure = Departure::HandedOver;
        let continued = self
            .ask_to_continue(daemon, space, (from, to), departure)
            .await;
        let answered = continued.is_ok();
        let error = continued.err();
        let recorded = self.record_continued((from, space), to, answered).await;
        self.after_continued(daemon, (from, space), to, (recorded, error))
            .await
    }

    /// Wait until `to`, which claimed the space `space` without answering,
    /// reports it, which proves it reopened it there, or its claim goes.
    /// A machine asked again for a space it has would refuse it, so the
    /// hub waits for the report instead.
    async fn await_report(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        (from, space): (&MemberId, &SpaceId),
        to: &MemberId,
        changes: &mut watch::Receiver<u64>,
    ) {
        loop {
            if changes.changed().await.is_err() {
                return;
            }
            let recorded = self.record_continued((from, space), to, false).await;
            if !self
                .after_continued(daemon, (from, space), to, (recorded, None))
                .await
            {
                return;
            }
        }
    }

    /// Act on what the end of the call asking `to` to continue the space
    /// `space` recorded, failing with `error` or not: retire `from`'s copy
    /// once the space went, or tell the user it stays. Returns whether the
    /// hub waits for `to`'s report.
    async fn after_continued(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        (from, space): (&MemberId, &SpaceId),
        to: &MemberId,
        (recorded, error): (Result<Step>, Option<anyhow::Error>),
    ) -> bool {
        match recorded {
            Ok(Step::Record(_)) => {
                self.retire_after_continuing(daemon, from).await;
                false
            }
            Ok(Step::Finish) => {
                let error = error.unwrap_or_else(|| anyhow!("it did not claim the space"));
                self.tell_not_continued(daemon, (from, space), to, &error)
                    .await;
                false
            }
            Ok(_) => {
                log!("hub: machine {to} claimed space {space} without answering");
                true
            }
            Err(error) => {
                log!("hub: could not record where space {space} went: {error:#}");
                false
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

    /// Record that the call asking `to` to continue the space `space`, which
    /// `from` handed over, ended, `answered` or not, as the directory says
    /// whether `to` claimed it. A report of the space that lists it under
    /// `to`, which comes once `to` reopened it, proves the claim as an
    /// answer does.
    pub(in crate::packages) async fn record_continued(
        &self,
        (from, space): (&MemberId, &SpaceId),
        to: &MemberId,
        answered: bool,
    ) -> Result<Step> {
        let (from, space, to) = (from.clone(), space.clone(), to.clone());
        let step = (self.store)
            .write(move |tx| {
                let claimed = directory::takeovers::taken_by(tx, &space, &to)?;
                let reported = directory::owner(tx, &space)?.as_ref() == Some(&to);
                let answered = answered || reported;
                let continued = Event::Continued { answered, claimed };
                records::change(tx, (&from, &space), continued)
            })
            .await?;
        // An unchanged one waits for another change, so a machine that
        // keeps failing its answer is not asked again at once.
        if step != Step::Unchanged {
            self.handovers.changed();
        }
        Ok(step)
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
    /// machine `from` for `departure`, answering the call here for the
    /// hub's own.
    pub(in crate::packages) async fn ask_to_continue(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (from, to): (&MemberId, &MemberId),
        departure: Departure,
    ) -> Result<()> {
        let from = self.hub_machine(daemon, from).await?.name;
        let call = Call::Continue {
            space: id.clone(),
            from,
            departure,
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
