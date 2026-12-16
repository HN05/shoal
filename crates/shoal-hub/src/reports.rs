use std::{
    collections::{HashMap, HashSet},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use anyhow::{Result, anyhow};
use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::{
    hub::{
        directory::{RegisteredRepository, Report, SpaceSummary},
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
use crate::{Hub, daemon::Daemon, directory::Held, log, time::UnixTime};

mod capacity;
mod launches;
pub(crate) mod seed_delays;
mod summaries;

use capacity::Measured;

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
struct Taken {
    read: u64,
    spaces: Option<HashSet<SpaceId>>,
    renumbered: Renumbered,
}

type Renumbered = HashMap<SpaceId, SpaceNumber>;

impl Taken {
    fn settles(&self, id: &SpaceId, number: SpaceNumber) -> bool {
        let given = self.renumbered.get(id);
        self.spaces
            .as_ref()
            .is_some_and(|spaces| spaces.contains(id))
            && given.is_none_or(|given| *given == number)
    }
}

impl Reported {
    fn begin(&self) -> u64 {
        self.begun.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// A report another
    /// link began before it changes nothing.
    fn took(&self, read: u64, spaces: HashSet<SpaceId>, renumbered: Renumbered) {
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
        let read = self.begun.load(Ordering::SeqCst);
        self.taken.send_replace(Taken {
            read,
            ..Taken::default()
        });
    }

    pub(crate) fn settled(&self, id: &SpaceId, number: SpaceNumber) -> bool {
        self.taken.borrow().settles(id, number)
    }

    fn ask(&self) -> u64 {
        let before = self.begun.load(Ordering::SeqCst);
        self.asked.notify_one();
        before
    }
}

pub(crate) enum Sink<'a> {
    Link(&'a Calls),
    Hub(MemberId),
}

type Sent = HashMap<SpaceId, (SpaceSummary, String)>;

impl Hub {
    #[cfg(feature = "test-support")]
    pub async fn report_own_snapshot(&self, daemon: &dyn Daemon) -> Result<()> {
        let own = self.own_member().await?;
        let held = self.held().await?;
        let spaces = self
            .space_summaries(daemon, &mut Default::default())
            .await?;
        let report = Report::Whole(spaces.into_values().collect());
        let floor = crate::notices::floor(&self.store.state());
        self.record_report(daemon, (&own, report, floor), (held, None), None)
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
        // Watch before reading, so a change in between still reports.
        let mut stored = self.store.watch_changes();
        let mut agents = daemon.signals().watch_agents();
        // Apart, so a registration read before its checkout had an origin
        // keeps no space's summary from naming it.
        let (mut origins, mut registered_origins) = Default::default();
        let first = async {
            let read = self.reported.begin();
            let held = self.held().await?;
            let sent = comparable(self.space_summaries(daemon, &mut origins).await?)?;
            let registered = (self.registrations(daemon, &mut registered_origins)).await?;
            let whole = sent.values().map(|(summary, _)| summary.clone()).collect();
            let mut medians = None;
            let report = (Report::Whole(whole), unsent(&mut measured, &mut medians));
            let holds = (held.clone(), Some(registered.clone()));
            let (answered, renumbered) = self.report(daemon, sink, report, (holds, None)).await?;
            (self.reported).took(read, sent.keys().cloned().collect(), renumbered);
            anyhow::Ok((sent, held, registered, medians, answered))
        };
        let (mut sent, mut held, mut registered, mut medians, mut answered) =
            self.slow_record.pass("hub report", first).await?;
        // Counted from the last report, so changes that report nothing do
        // not put the next one off.
        let mut reported = Instant::now();
        loop {
            let (mut moved, mut asked) = (false, false);
            tokio::select! {
                changed = stored.changed() => changed?,
                changed = agents.changed() => changed?,
                changed = measured.changed() => {
                    changed?;
                    moved = true;
                }
                () = self.reported.asked.notified() => asked = true,
                () = tokio::time::sleep_until(reported + QUIET) => {}
            }
            tokio::time::sleep(settling(asked)).await;
            stored.borrow_and_update();
            agents.borrow_and_update();
            let reporting = async {
                let read = self.reported.begin();
                let holds = self.held().await?;
                let current = comparable(self.space_summaries(daemon, &mut origins).await?)?;
                let registrations = (self.registrations(daemon, &mut registered_origins)).await?;
                let changes = changes(&sent, &current);
                let repositories = (registrations != registered).then(|| registrations.clone());
                // The capacity lists what each registration can launch.
                if repositories.is_some() {
                    self.capacity_changed();
                }
                if reported.elapsed() >= QUIET
                    || changes.is_some()
                    || holds != held
                    || repositories.is_some()
                    || moved
                    || asked
                {
                    let changes = changes.unwrap_or_else(|| Report::Changes {
                        changed: Vec::new(),
                        removed: Vec::new(),
                    });
                    let report = (changes, unsent(&mut measured, &mut medians));
                    let holds = ((holds.clone(), repositories), Some(answered));
                    let renumbered;
                    (answered, renumbered) = self.report(daemon, sink, report, holds).await?;
                    (self.reported).took(read, current.keys().cloned().collect(), renumbered);
                    reported = Instant::now();
                }
                anyhow::Ok((current, holds, registrations))
            };
            (sent, held, registered) = self.slow_record.pass("hub report", reporting).await?;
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

    async fn wait_for_report(&self, matches: impl Fn(&HashSet<SpaceId>) -> bool) -> bool {
        let mut taken = self.reported.taken.subscribe();
        let before = self.reported.ask();
        let report = taken
            .wait_for(|taken| taken.read > before && taken.spaces.as_ref().is_some_and(&matches));
        matches!(tokio::time::timeout(LISTED_WAIT, report).await, Ok(Ok(_)))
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
        ((held, repositories), heard): (
            (Held, Option<Vec<RegisteredRepository>>),
            Option<Revision>,
        ),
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
                self.capacities
                    .keep((own, None), &report, capacity, medians);
                let held = (held, repositories);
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
                    repositories,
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

fn comparable(summaries: HashMap<SpaceId, SpaceSummary>) -> Result<Sent> {
    (summaries.into_iter())
        .map(|(id, summary)| {
            let json = serde_json::to_string(&summary)?;
            Ok((id, (summary, json)))
        })
        .collect()
}

fn changes(before: &Sent, after: &Sent) -> Option<Report> {
    let changed: Vec<SpaceSummary> = (after.iter())
        .filter(|(id, (_, json))| before.get(*id).is_none_or(|(_, sent)| sent != json))
        .map(|(_, (summary, _))| summary.clone())
        .collect();
    let removed: Vec<SpaceId> = (before.keys())
        .filter(|id| !after.contains_key(*id))
        .cloned()
        .collect();
    (!changed.is_empty() || !removed.is_empty()).then_some(Report::Changes { changed, removed })
}

#[cfg(test)]
mod tests;
