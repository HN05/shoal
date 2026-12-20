mod work;

use std::time::Duration;

use anyhow::Result;
use backon::ExponentialBuilder;
use futures_util::future::{Either, pending};
use shoal_retry::Delays;
use shoal_store::Write;
use shoal_store::watches::{Changes, Watch};

use super::decide::{self, Check, Move};
use super::follow_ups::FollowUps;
use super::records::{self, Step};
use crate::{Demos, daemon::Daemon, log, time::UnixTime};
use work::{Deadlines, Work};

impl Demos {
    /// The watch of what a pass of [`Self::run_starts`] reads: the starts
    /// and the launches that requested them.
    pub fn watch_start_inputs(&self) -> Watch {
        self.store.watch_records(records::driver_interests())
    }

    /// The first pass checks every start, so a restart misses no change.
    pub async fn run_starts(&self, daemon: &dyn Daemon) {
        let mut changes = self.watch_start_inputs();
        let mut deadlines = Deadlines::default();
        let mut retries = Delays::new(pass_retries());
        let mut work = Work::every_start();
        loop {
            let now = self.start_clock.now();
            work.add_launches(deadlines.take_due(now));
            let wake_at = match self.drive_starts(daemon, &work).await {
                Ok(pass) => {
                    deadlines.record(&work, pass.checked);
                    work = Work::default();
                    if pass.refused.is_empty() {
                        retries.reset();
                        deadlines.next()
                    } else {
                        work.add_launches(pass.refused);
                        Some(earliest(deadlines.next(), now + retries.take()))
                    }
                }
                Err(error) => {
                    log!("demo starts: {error:#}");
                    Some(earliest(deadlines.next(), now + retries.take()))
                }
            };
            let wait = wake_at.map(|at| at.duration_since(self.start_clock.now()));
            work.add_changes(next_changes(&mut changes, wait).await);
        }
    }

    async fn drive_starts(&self, daemon: &dyn Daemon, work: &Work) -> Result<Pass> {
        if work.is_empty() {
            return Ok(Pass::default());
        }
        let _operation = self.gates.operation().await;
        let work = work.clone();
        let now = self.start_clock.now();
        let (follow_ups, checked) = self
            .store
            .write(move |tx| {
                let mut follow_ups = FollowUps::default();
                let mut checked = Vec::new();
                for launch in work.launches(&tx.state()) {
                    let (moved, until) = check_start(tx, &launch, now)?;
                    follow_ups = follow_ups.and(moved);
                    checked.push((launch, until));
                }
                Ok((follow_ups, checked))
            })
            .await?;
        let refused = self.follow_up(daemon, follow_ups).await;
        Ok(Pass { checked, refused })
    }

    /// The wrapper may have recorded its demo while the pass read its screen,
    /// so the transaction checks the timeout again.
    pub(super) async fn time_out(&self, launch: &str, error: String) -> Result<()> {
        let launch = launch.to_owned();
        let now = self.start_clock.now();
        (self.store)
            .write(move |tx| {
                let Some(start) = records::find(&tx.state(), &launch) else {
                    return Ok(());
                };
                let own = crate::records::of_start(&tx.state(), &start);
                if !matches!(
                    decide::advance(&start, own.as_slice(), now),
                    Some(Move::TimedOut(_))
                ) {
                    return Ok(());
                }
                records::fail(tx, &launch, Step::Placing, error, now)
            })
            .await
    }
}

#[derive(Debug, Default)]
struct Pass {
    /// When each checked start is due again.
    checked: Vec<(String, Option<UnixTime>)>,
    /// The starts whose time-out the store refused, which the driver checks
    /// again after a delay.
    refused: Vec<String>,
}

fn earliest(deadline: Option<UnixTime>, retry: UnixTime) -> UnixTime {
    deadline.map_or(retry, |deadline| deadline.min(retry))
}

/// A move or a forgotten start changes the start's record, which brings it
/// back to the next pass.
fn check_start(
    tx: &Write<'_>,
    launch: &str,
    now: UnixTime,
) -> Result<(FollowUps, Option<UnixTime>)> {
    let Some(start) = records::find(&tx.state(), launch) else {
        return Ok((FollowUps::default(), None));
    };
    let own = crate::records::of_start(&tx.state(), &start);
    Ok(match decide::check(&start, own.as_slice(), now) {
        Check::Move(Move::To(state, effect)) => {
            let from = start.state.step();
            let moved = records::transition(tx, launch, from, &state, effect, now)?;
            (moved, None)
        }
        Check::Move(Move::TimedOut(placed)) => (FollowUps::time_out(start, placed), None),
        Check::Forget => {
            records::forget(tx, launch);
            (FollowUps::default(), None)
        }
        Check::Wait { until } => (FollowUps::default(), until),
    })
}

/// A deadline also takes the changes committed since the pass, so one pass
/// checks both.
async fn next_changes(changes: &mut Watch, wait: Option<Duration>) -> Option<Changes> {
    let deadline = match wait {
        Some(wait) => Either::Left(tokio::time::sleep(wait)),
        None => Either::Right(pending()),
    };
    tokio::select! {
        changed = changes.changed() => Some(changed),
        () = deadline => changes.drain(),
    }
}

/// How long the driver waits before it checks again the starts of a pass, or
/// of a time-out, that the store refused.
fn pass_retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(Duration::from_secs(30))
}

#[cfg(test)]
mod tests;
