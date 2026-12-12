//! A machine's reports of its spaces, capacity and repositories to the hub.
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
mod summaries;

use capacity::Measured;

/// Lets a burst of changes settle into one report.
pub(crate) const SETTLE: Duration = Duration::from_millis(500);

/// How long a report waits for more changes: none when a wait `asked` for
/// it, since what the wait needs was committed before it asked.
fn settling(asked: bool) -> Duration {
    match asked {
        true => Duration::ZERO,
        false => SETTLE,
    }
}

/// How long a machine goes without a report before it reports that nothing
/// changed. The answer brings the numbers the hub changed on its own, as
/// when another machine ending a space makes this machine's copy the listed
/// one.
pub(crate) const QUIET: Duration = Duration::from_secs(5 * 60);

/// How long a machine waits to report all its spaces again after a report
/// failed.
pub(crate) const RETRY: Duration = Duration::from_secs(30);

/// How long a machine waits for the hub to take a report of a space
/// another machine looks for there before it goes on anyway.
pub(crate) const LISTED_WAIT: Duration = Duration::from_secs(30);

/// What the hub took of this machine's reports, and the reports a wait
/// for it asks for.
#[derive(Default)]
pub(crate) struct Reported {
    taken: watch::Sender<Taken>,
    /// How many reports this machine began to read, which numbers them.
    begun: AtomicU64,
    asked: Notify,
}

/// The last report the hub took: its number, the spaces it listed and
/// the number the hub's answer gave each space it renumbers.
#[derive(Default)]
struct Taken {
    read: u64,
    spaces: HashSet<SpaceId>,
    renumbered: Renumbered,
}

/// The number the hub's answer to a report gave each space it renumbers.
type Renumbered = HashMap<SpaceId, SpaceNumber>;

impl Taken {
    /// Whether the space `id`, which holds `number` here, holds the number
    /// the hub keeps for it: the report listed it, and the answer gave it
    /// no other.
    fn settles(&self, id: &SpaceId, number: SpaceNumber) -> bool {
        let given = self.renumbered.get(id);
        self.spaces.contains(id) && given.is_none_or(|given| *given == number)
    }
}

impl Reported {
    /// Numbers a report this machine begins to read now.
    fn begin(&self) -> u64 {
        self.begun.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// The hub took report `read`, which listed `spaces`, and answered it
    /// with `renumbered`. A report another link began before it changes
    /// nothing.
    fn took(&self, read: u64, spaces: HashSet<SpaceId>, renumbered: Renumbered) {
        self.taken.send_if_modified(|taken| {
            let newer = read > taken.read;
            if newer {
                *taken = Taken {
                    read,
                    spaces,
                    renumbered,
                };
            }
            newer
        });
    }

    /// Forget what the hub's answers to the reports begun so far settled,
    /// since the hub this machine reports to from now on numbers its spaces
    /// anew. An answer to one of those reports that comes later settles
    /// nothing.
    pub(crate) fn forget(&self) {
        let read = self.begun.load(Ordering::SeqCst);
        self.taken.send_replace(Taken {
            read,
            ..Taken::default()
        });
    }

    /// Whether the space `id`, which holds `number` here, holds the number
    /// the hub keeps for it, as of the last report the hub took.
    pub(crate) fn settled(&self, id: &SpaceId, number: SpaceNumber) -> bool {
        self.taken.borrow().settles(id, number)
    }

    /// Asks for a report though nothing changed, and returns the number of
    /// the last report begun before it.
    fn ask(&self) -> u64 {
        let before = self.begun.load(Ordering::SeqCst);
        self.asked.notify_one();
        before
    }
}

/// Where a machine's reports go.
pub(crate) enum Sink<'a> {
    /// To the hub, over this machine's link.
    Link(&'a Calls),
    /// To this daemon's own directory, as the hub's machine `MemberId`.
    Hub(MemberId),
}

/// What a sink last took: each space's summary, with its JSON to compare.
type Sent = HashMap<SpaceId, (SpaceSummary, String)>;

impl Hub {
    /// Report this machine's spaces to `sink` until a report fails: all of
    /// them, then each change, and at least every [`QUIET`], each with the
    /// capacity and runs this machine measures meanwhile. Tells `sink` why a
    /// report failed, apart from the report.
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

    /// Report this machine's spaces to `sink` as [`Self::report_spaces`]
    /// does, with the latest capacity and runs `measured` holds, and again
    /// whenever they change.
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

    /// Wait until the hub took a report of this machine's space `id` that
    /// this machine began to read after the call, so other machines find it
    /// there as it is now. A machine that started a space for another waits
    /// before it answers, so that machine can follow, attach to and name it
    /// at once. One that sends another a space below it waits before it
    /// asks: an earlier report may list a parent made just before as still
    /// preparing, which the other machine refuses as a parent. It stops
    /// waiting after [`LISTED_WAIT`], as when the link went down, and
    /// returns whether the hub took it.
    pub async fn listed(&self, id: &SpaceId) -> bool {
        let mut taken = self.reported.taken.subscribe();
        let before = self.reported.ask();
        let listed = taken.wait_for(|taken| taken.read > before && taken.spaces.contains(id));
        matches!(tokio::time::timeout(LISTED_WAIT, listed).await, Ok(Ok(_)))
    }

    /// Report the hub's own machine's spaces and alerts to the hub while
    /// this daemon takes the hub role, until the daemon stops; while it
    /// does not, number them on its own unless it joined a hub.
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

    /// Report this machine's spaces over its link to the hub for as long
    /// as the link stays open; after a report fails, it reports them all
    /// again once [`RETRY`] passes.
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

    /// What this machine holds of the spaces it has not.
    async fn held(&self) -> Result<Held> {
        let records = self.records.clone();
        (self.store)
            .read(move |db| {
                Ok(Held {
                    reserved: records.spaces().reserved_numbers(db)?,
                    kept: records.spaces().kept_removed(db)?,
                    present: sorted(records.spaces().space_ids(db)?),
                })
            })
            .await
    }

    /// Send `report` to `sink`, with what this machine `measured` of its
    /// capacity and runs, what it `held` of the spaces it does not
    /// have, its `repositories`, none when unchanged, and the revision of
    /// the last answer this machine `heard` on this link before it wrote the
    /// report. Numbers this machine's spaces from the hub's answer, and
    /// returns its revision with the number it gave each space it
    /// renumbers. While the machine has no capacity to send,
    /// first tells `sink` why.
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
        let numbering = match sink {
            Sink::Hub(own) => {
                self.capacities
                    .keep((own, None), &report, capacity, medians);
                let held = (held, repositories);
                (self.record_report(daemon, (own, report), held, heard)).await?
            }
            Sink::Link(calls) => {
                let call = Call::Report {
                    report,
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
        let answered = numbering.answered_in;
        let renumbered = (numbering.renumbered.iter())
            .map(|renumbering| (renumbering.space.clone(), renumbering.number))
            .collect();
        self.take_numbering(daemon, numbering).await?;
        Ok((answered, renumbered))
    }

    /// Tell `sink` that this machine could not give it its capacity, as
    /// `unreported` says; the log records a failure to tell the hub.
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

/// `ids` in order, so reports that hold the same spaces compare equal.
fn sorted(ids: std::collections::HashSet<SpaceId>) -> Vec<SpaceId> {
    let mut ids: Vec<_> = ids.into_iter().collect();
    ids.sort();
    ids
}

/// The latest of what `measured` holds, its medians only where they differ
/// from the `sent` ones, which they then replace.
fn unsent(measured: &mut watch::Receiver<Measured>, sent: &mut Option<Medians>) -> Measured {
    let mut measured = measured.borrow_and_update().clone();
    match measured.medians == *sent {
        true => measured.medians = None,
        false => sent.clone_from(&measured.medians),
    }
    measured
}

/// `summaries` with the JSON each compares by.
fn comparable(summaries: HashMap<SpaceId, SpaceSummary>) -> Result<Sent> {
    (summaries.into_iter())
        .map(|(id, summary)| {
            let json = serde_json::to_string(&summary)?;
            Ok((id, (summary, json)))
        })
        .collect()
}

/// What changed from `before` to `after`, none when nothing did.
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
