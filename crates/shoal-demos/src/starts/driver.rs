//! The driver of demo starts: each pass moves the starts that claim their
//! demo's name on, in one transaction, then starts the effects of what it
//! moved; it passes again on each change to the store and at the earliest
//! deadline.
use anyhow::Result;
use futures_util::future::{Either, pending};
use shoal_protocol::demos::Launch;

use super::decide::{self, Effect, Failure, Move};
use super::records::{self, Start, State, Step};
use crate::{Demos, daemon::Daemon, log, time::UnixTime};

/// What a pass leaves to do once its transaction commits.
enum FollowUp {
    /// Start this effect of the start.
    Apply(Box<Start>, Effect),
    /// Fail the start, whose demo did not run in time, with what the place
    /// of its recorded launch shows.
    TimeOut(Box<Start>, Option<Box<Launch>>),
}

impl Demos {
    /// Drive the demo starts for as long as the daemon runs. The first pass
    /// asks again the demos that recorded starts replace to stop, since a
    /// restart may have cut those requests off.
    pub async fn run_starts(&self, daemon: &dyn Daemon) {
        let mut changes = self.store.watch_changes();
        let mut resuming = true;
        loop {
            changes.borrow_and_update();
            let next = match self.drive_starts(daemon, resuming).await {
                Ok(next) => next,
                Err(error) => {
                    log!("demo starts: {error:#}");
                    None
                }
            };
            resuming = false;
            let deadline = match next {
                Some(at) => Either::Left(tokio::time::sleep(at.duration_since(UnixTime::now()))),
                None => Either::Right(pending()),
            };
            tokio::select! {
                _ = changes.changed() => {}
                () = deadline => {}
            }
        }
    }

    /// One pass; returns the earliest deadline of the starts that still
    /// wait.
    async fn drive_starts(&self, daemon: &dyn Daemon, resuming: bool) -> Result<Option<UnixTime>> {
        let (follow_ups, next) = self
            .store
            .write(move |tx| {
                let now = UnixTime::now();
                records::forget_ended(tx, now - decide::KEPT)?;
                let mut follow_ups = Vec::new();
                let mut next: Option<UnixTime> = None;
                for start in records::claiming(tx)? {
                    if resuming && let State::Replacing(execution) = &start.state {
                        let stop = Effect::Stop(execution.clone());
                        follow_ups.push(FollowUp::Apply(Box::new(start.clone()), stop));
                    }
                    let demos = crate::records::list(tx, Some(&start.workspace))?;
                    match decide::advance(&start, &demos, now) {
                        Some(Move::To(state, effect)) => {
                            let from = start.state.step();
                            if records::transition(tx, &start.launch, from, &state, now)?
                                && let Some(effect) = effect
                            {
                                follow_ups.push(FollowUp::Apply(Box::new(start), effect));
                            }
                        }
                        Some(Move::TimedOut(launch)) => {
                            follow_ups.push(FollowUp::TimeOut(Box::new(start), launch));
                        }
                        None => {
                            if let Some(at) = decide::deadline(&start) {
                                next = Some(next.map_or(at, |next| next.min(at)));
                            }
                        }
                    }
                }
                Ok((follow_ups, next))
            })
            .await?;
        for follow_up in follow_ups {
            match follow_up {
                FollowUp::Apply(start, effect) => self.apply(daemon, &start, effect).await,
                FollowUp::TimeOut(start, launch) => {
                    let screen = match launch {
                        Some(launch) => {
                            (daemon.hosts().demo_screen(&launch).await).unwrap_or_default()
                        }
                        None => String::new(),
                    };
                    let error = Failure::NotStarted.message(&start.name, &screen);
                    self.fail(&start.launch, Step::Placing, error).await?;
                }
            }
        }
        Ok(next)
    }
}
