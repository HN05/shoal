use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use anyhow::{Result, anyhow};
use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::{
    hub::{
        directory::Report,
        link::{Call, Reply},
        numbering::Revision,
        placement::{Unreportable, Unreported},
    },
    placement::speeds::Medians,
};
use tokio::{
    sync::{Notify, watch},
    time::Instant,
};

use super::session::Calls;
use crate::{
    Hub,
    daemon::Daemon,
    directory::{Held, Inventory},
    log,
    time::UnixTime,
};

mod capacity;
mod inputs;
mod launches;
mod refresh;
pub(crate) mod seed_delays;
mod sent;
pub(crate) mod summaries;

use capacity::Measured;
use inputs::Inputs;
use refresh::Reporting;

pub(crate) const SETTLE: Duration = Duration::from_millis(500);

/// A wait that `asked` for the report needs no settling, since what the wait needs was committed before it asked.
fn settling(asked: bool) -> Duration {
    match asked {
        true => Duration::ZERO,
        false => SETTLE,
    }
}

/// The answer to a report brings the numbers the hub changed on its own, as
/// when another machine ending a space makes this machine's copy the listed
/// one.
pub(crate) const QUIET: Duration = Duration::from_secs(5 * 60);

pub(crate) const RETRY: Duration = Duration::from_secs(30);

pub(crate) const LISTED_WAIT: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(crate) struct Reported {
    taken: watch::Sender<Taken>,
    begun: AtomicU64,
    asked: Notify,
}

#[derive(Default)]
pub(crate) struct Taken {
    read: u64,
    spaces: Option<Arc<HashSet<SpaceId>>>,
    renumbered: Renumbered,
}

type Renumbered = HashMap<SpaceId, SpaceNumber>;

impl Taken {
    #[cfg(test)]
    pub(crate) fn listing(spaces: HashSet<SpaceId>) -> Self {
        Self {
            spaces: Some(Arc::new(spaces)),
            ..Self::default()
        }
    }

    /// The hub answers a report once its directory recorded the report's
    /// spaces, so it lists each under this machine unless another lists it.
    pub(crate) fn lists(&self, id: &SpaceId) -> bool {
        (self.spaces.as_ref()).is_some_and(|spaces| spaces.contains(id))
    }

    fn settles(&self, id: &SpaceId, number: SpaceNumber) -> bool {
        let given = self.renumbered.get(id);
        self.lists(id) && given.is_none_or(|given| *given == number)
    }
}

impl Reported {
    fn begin(&self) -> u64 {
        self.begun.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// A report another
    /// link began before it changes nothing.
    pub(crate) fn took(&self, read: u64, spaces: Arc<HashSet<SpaceId>>, renumbered: Renumbered) {
        self.taken.send_if_modified(|taken| {
            let newer = read > taken.read;
            if newer {
                *taken = Taken {
                    read,
                    spaces: Some(spaces),
                    renumbered,
                };
            }
            newer
        });
    }

    pub(crate) fn forget(&self) {
        let read = self.begun();
        self.taken.send_replace(Taken {
            read,
            ..Taken::default()
        });
    }

    pub(crate) fn begun(&self) -> u64 {
        self.begun.load(Ordering::SeqCst)
    }

    /// Whether a report begun later than `after` settled `number`.
    pub(crate) fn settled(&self, id: &SpaceId, number: SpaceNumber, after: u64) -> bool {
        let taken = self.taken.borrow();
        taken.read > after && taken.settles(id, number)
    }

    pub(crate) fn lists(&self, id: &SpaceId) -> bool {
        self.taken.borrow().lists(id)
    }

    pub(crate) fn watch(&self) -> watch::Receiver<Taken> {
        self.taken.subscribe()
    }

    pub(crate) fn ask(&self) -> u64 {
        let before = self.begun();
        self.asked.notify_one();
        before
    }
}

pub(crate) enum Sink<'a> {
    Link(&'a Calls),
    Hub(MemberId),
}

impl Hub {
    #[cfg(feature = "test-support")]
    pub async fn report_own_snapshot(&self, daemon: &dyn Daemon) -> Result<()> {
        let own = self.own_member().await?;
        let held = self.held().await?;
        let spaces = self.space_summaries(daemon, None).await?;
        let report = Report::Whole(spaces);
        let floor = crate::notices::floor(&self.store.state());
        self.record_report(
            daemon,
            (&own, report, floor),
            (held, Inventory::default()),
            None,
        )
        .await?;
        Ok(())
    }

    async fn report_spaces(&self, daemon: &dyn Daemon, sink: Sink<'_>) -> Result<()> {
        let (measuring, measured) = watch::channel(Measured::default());
        let reported = tokio::select! {
            reported = self.report_changes(daemon, &sink, measured) => reported,
            never = self.keep_measuring(daemon, measuring) => match never {},
        };
        if let Err(error) = &reported {
            let unreported = Unreported::new(Unreportable::Report, error);
            self.tell_unreported(&sink, unreported).await;
        }
        reported
    }

    async fn report_changes(
        &self,
        daemon: &dyn Daemon,
        sink: &Sink<'_>,
        mut measured: watch::Receiver<Measured>,
    ) -> Result<()> {
        let mut inputs = Inputs::watch(self, daemon, sink);
        let mut reporting = Reporting::default();
        let first = async {
            let read = self.reported.begin();
            inputs.track(daemon).await;
            self.read_reporting(daemon, &mut reporting).await?;
            let report = (
                reporting.sent.whole(),
                unsent(&mut measured, &mut reporting.medians),
            );
            let inventory = Inventory {
                repositories: Some(reporting.registered.clone()),
                worktrees: Some(reporting.worktrees.clone()),
            };
            let holds = (reporting.held.clone(), inventory);
            let (answered, renumbered) = self.report(daemon, sink, report, (holds, None)).await?;
            (self.reported).took(read, reporting.sent.ids(), renumbered);
            anyhow::Ok(answered)
        };
        let mut answered = self.slow_record.pass("hub report", first).await?;
        // Counted from the last report, so changes that report nothing do
        // not put the next one off.
        let mut reported = Instant::now();
        // Reading every input again now and then picks up what changes
        // without a commit or a signal, such as an expiry.
        let mut refreshed = Instant::now();
        loop {
            let quiet = reported.min(refreshed) + QUIET;
            let mut pending = inputs.next(self, daemon, &mut measured, quiet).await?;
            if pending.quiet {
                pending.every();
                refreshed = Instant::now();
            }
            let pass = async {
                let read = self.reported.begin();
                let held = match pending.holds {
                    true => self.refresh_holds(&mut reporting).await?,
                    false => None,
                };
                let repositories = match pending.registrations {
                    true => self.refresh_registrations(daemon, &mut reporting).await?,
                    false => None,
                };
                let worktrees = match pending.worktrees {
                    true => self.refresh_worktrees(&mut reporting),
                    false => None,
                };
                // The capacity lists what each registration can launch.
                if repositories.is_some() {
                    self.capacity_changed();
                }
                let changes =
                    (self.refresh_summaries(daemon, &mut reporting, pending.spaces)).await?;
                if pending.quiet
                    || pending.asked
                    || pending.measured
                    || changes.is_some()
                    || held.is_some()
                    || repositories.is_some()
                    || worktrees.is_some()
                {
                    let changes = changes.unwrap_or_else(|| Report::Changes {
                        changed: Vec::new(),
                        removed: Vec::new(),
                    });
                    let report = (changes, unsent(&mut measured, &mut reporting.medians));
                    let inventory = Inventory {
                        repositories,
                        worktrees,
                    };
                    let holds = ((reporting.held.clone(), inventory), Some(answered));
                    let renumbered;
                    (answered, renumbered) = self.report(daemon, sink, report, holds).await?;
                    (self.reported).took(read, reporting.sent.ids(), renumbered);
                    reported = Instant::now();
                }
                anyhow::Ok(())
            };
            self.slow_record.pass("hub report", pass).await?;
        }
    }

    /// A machine that started a space for another waits
    /// before it answers, so that machine can follow, attach to and name it
    /// at once. One that sends another a space below it waits before it
    /// asks: an earlier report may list a parent made just before as still
    /// preparing, which the other machine refuses as a parent.
    pub async fn listed(&self, id: &SpaceId) -> bool {
        self.wait_for_report(|spaces| spaces.contains(id)).await
    }

    pub async fn report_removals(&self, ids: &[SpaceId]) -> Result<()> {
        let confirmed = self
            .wait_for_report(|spaces| ids.iter().all(|id| !spaces.contains(id)))
            .await;
        anyhow::ensure!(
            confirmed,
            "the hub has not confirmed the removals. The records stay here. Retry the move once this machine reports to the hub"
        );
        Ok(())
    }

    /// Whether the hub took a report of this machine begun after the call, so
    /// it knows every worktree recorded before it.
    pub async fn reported_now(&self) -> bool {
        self.wait_for_report(|_| true).await
    }

    async fn wait_for_report(&self, matches: impl Fn(&HashSet<SpaceId>) -> bool) -> bool {
        let mut taken = self.reported.taken.subscribe();
        let before = self.reported.ask();
        let report = taken
            .wait_for(|taken| taken.read > before && taken.spaces.as_deref().is_some_and(&matches));
        matches!(tokio::time::timeout(LISTED_WAIT, report).await, Ok(Ok(_)))
    }

    /// Has the machines `members` report again, since the answers to their
    /// last reports are out of date. One it cannot reach reports as it
    /// connects.
    pub(crate) async fn ask_for_reports(&self, members: BTreeSet<MemberId>) -> Result<()> {
        if members.is_empty() {
            return Ok(());
        }
        let own = self.own_member().await?;
        for member in members {
            if member == own {
                self.reported.ask();
            } else if let Some(calls) = self.links.calls(&member) {
                tokio::spawn(async move {
                    if let Err(error) = calls.call(Call::ReportAgain).await {
                        log!("hub: could not ask {member} for a report: {error:#}");
                    }
                });
            }
        }
        Ok(())
    }

    pub(super) async fn report_own_spaces(&self, daemon: &dyn Daemon) {
        let mut reloaded = self.config.watch();
        loop {
            if self.is_hub(daemon) {
                self.reported.forget();
                let reported = async {
                    let own = self.own_member().await?;
                    let alerts = Sink::Hub(own.clone());
                    tokio::select! {
                        reported = self.report_spaces(daemon, Sink::Hub(own)) => reported,
                        reported = self.report_alerts(daemon, &alerts) => reported,
                    }
                };
                tokio::select! {
                    result = reported => {
                        if let Err(error) = result {
                            log!("hub: could not report this machine's spaces: {error:#}");
                        }
                        tokio::time::sleep(RETRY).await;
                        continue;
                    }
                    changed = reloaded.changed() => {
                        if changed.is_err() {
                            return;
                        }
                    }
                }
            } else {
                if let Err(error) = self.forget_numbering_unless_joined().await {
                    log!("hub: could not stop numbering from the hub's sequence: {error:#}");
                }
                if reloaded.changed().await.is_err() {
                    return;
                }
            }
            reloaded.borrow_and_update();
        }
    }

    pub(super) async fn keep_reporting(
        &self,
        daemon: &dyn Daemon,
        calls: &Calls,
    ) -> std::convert::Infallible {
        loop {
            if let Err(error) = self.report_spaces(daemon, Sink::Link(calls)).await {
                log!("hub: could not report this machine's spaces: {error:#}");
            }
            tokio::time::sleep(RETRY).await;
        }
    }

    async fn held(&self) -> Result<Held> {
        let records = self.records.clone();
        (self.store)
            .read(move |db| {
                let mut kept = records.spaces().kept_removed(db)?;
                kept.restored = crate::pending_restores::ids(db.state());
                Ok(Held {
                    deferred: crate::notices::reservations::pending(db.state()),
                    reserved: records.spaces().reserved_numbers(db)?,
                    kept,
                    present: sorted(records.spaces().space_ids(db.state())),
                })
            })
            .await
    }

    async fn report(
        &self,
        daemon: &dyn Daemon,
        sink: &Sink<'_>,
        (report, measured): (Report, Measured),
        ((held, inventory), heard): ((Held, Inventory), Option<Revision>),
    ) -> Result<(Revision, Renumbered)> {
        let Measured {
            capacity,
            medians,
            unmeasured,
        } = measured;
        if let Some(unmeasured) = unmeasured {
            self.tell_unreported(sink, unmeasured).await;
        }
        let notice_floor = crate::notices::floor(&self.store.state());
        let mut numbering = match sink {
            Sink::Hub(own) => {
                self.keep_capacity((own, None), &report, capacity, medians);
                let held = (held, inventory);
                (self.record_report(daemon, (own, report, notice_floor), held, heard)).await?
            }
            Sink::Link(calls) => {
                let call = Call::Report {
                    report,
                    notice_floor,
                    deferred: held.deferred,
                    reserved: held.reserved,
                    kept: held.kept,
                    present: held.present,
                    capacity,
                    medians,
                    repositories: inventory.repositories,
                    worktrees: inventory.worktrees,
                    sent_at: UnixTime::now(),
                    heard,
                };
                match calls.call(call).await? {
                    Reply::Reported(numbering) => numbering,
                    reply => return Err(anyhow!("the hub answered with an unexpected {reply:?}")),
                }
            }
        };
        if numbering.refresh_completions {
            self.reported.asked.notify_one();
        }
        self.acknowledge_restores(
            std::mem::take(&mut numbering.accepted_restores),
            numbering.notice_floor,
            std::mem::take(&mut numbering.reservations),
        )
        .await?;
        let answered = numbering.answered_in;
        let renumbered = (numbering.renumbered.iter())
            .map(|renumbering| (renumbering.space.clone(), renumbering.number))
            .collect();
        self.take_numbering(daemon, numbering).await?;
        Ok((answered, renumbered))
    }

    async fn tell_unreported(&self, sink: &Sink<'_>, unreported: Unreported) {
        match sink {
            Sink::Hub(own) => self.capacities.keep_unreported((own, None), unreported),
            Sink::Link(calls) => match calls.call(Call::Unreported { unreported }).await {
                Ok(Reply::Delivered) => {}
                Ok(reply) => log!(
                    "hub: the hub answered why it lacks this machine's capacity with an unexpected {reply:?}"
                ),
                Err(error) => log!(
                    "hub: could not tell the hub why it lacks this machine's capacity: {error:#}"
                ),
            },
        }
    }
}

/// Sorted so reports that hold the same spaces compare equal.
fn sorted(ids: std::collections::HashSet<SpaceId>) -> Vec<SpaceId> {
    let mut ids: Vec<_> = ids.into_iter().collect();
    ids.sort();
    ids
}

fn unsent(measured: &mut watch::Receiver<Measured>, sent: &mut Option<Medians>) -> Measured {
    let mut measured = measured.borrow_and_update().clone();
    match measured.medians == *sent {
        true => measured.medians = None,
        false => sent.clone_from(&measured.medians),
    }
    measured
}

#[cfg(test)]
mod tests;
