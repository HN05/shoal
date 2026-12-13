use anyhow::Result;
use futures_util::future::{Either, pending};

use super::decide::{self, Move};
use super::follow_ups::FollowUps;
use super::records::{self, Step};
use crate::{Demos, daemon::Daemon, log, time::UnixTime};

impl Demos {
    pub async fn run_starts(&self, daemon: &dyn Daemon) {
        let mut changes = self.store.watch_changes();
        loop {
            changes.borrow_and_update();
            let next = match self.drive_starts(daemon).await {
                Ok(next) => next,
                Err(error) => {
                    log!("demo starts: {error:#}");
                    None
                }
            };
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

    async fn drive_starts(&self, daemon: &dyn Daemon) -> Result<Option<UnixTime>> {
        let _operation = self.gates.operation().await;
        let (follow_ups, next) = self
            .store
            .write(move |tx| {
                let now = UnixTime::now();
                records::forget_ended(tx, now - decide::KEPT);
                let mut follow_ups = FollowUps::default();
                let mut next: Option<UnixTime> = None;
                for start in records::claiming(&tx.state()) {
                    let demos = crate::records::list(&tx.state(), Some(&start.workspace));
                    match decide::advance(&start, &demos, now) {
                        Some(Move::To(state, effect)) => {
                            let from = start.state.step();
                            let moved =
                                records::transition(tx, &start.launch, from, &state, effect, now)?;
                            follow_ups = follow_ups.and(moved);
                        }
                        Some(Move::TimedOut(launch)) => {
                            follow_ups = follow_ups.and(FollowUps::time_out(start, launch));
                        }
                        None => {
                            if let Some(at) = decide::deadline(&start, &demos) {
                                next = Some(next.map_or(at, |next| next.min(at)));
                            }
                        }
                    }
                }
                Ok((follow_ups, next))
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(next)
    }

    /// The wrapper may have recorded its demo while the pass read its screen,
    /// so the transaction checks the timeout again.
    pub(super) async fn time_out(&self, launch: &str, error: String) -> Result<()> {
        let launch = launch.to_owned();
        (self.store)
            .write(move |tx| {
                let Some(start) = records::find(&tx.state(), &launch) else {
                    return Ok(());
                };
                let demos = crate::records::list(&tx.state(), Some(&start.workspace));
                let now = UnixTime::now();
                if !matches!(
                    decide::advance(&start, &demos, now),
                    Some(Move::TimedOut(_))
                ) {
                    return Ok(());
                }
                records::fail(tx, &launch, Step::Placing, error, now)
            })
            .await
    }
}
