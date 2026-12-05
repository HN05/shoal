//! What a demo start's transitions leave to do once their transaction
//! commits, which the service runs in one place.
use shoal_protocol::demos::Launch;

use super::decide::{Effect, Failure};
use super::records::Start;
use crate::{Demos, daemon::Daemon, log};

/// The effects a committed transaction starts.
#[must_use = "a transition's effects start only through `Demos::follow_up`"]
#[derive(Default)]
pub(crate) struct FollowUps(Vec<FollowUp>);

enum FollowUp {
    /// Start this effect of the start.
    Apply(Box<Start>, Effect),
    /// Fail the start, whose wrapper did not record its demo in time, with
    /// what the place of its launch shows.
    TimeOut(Box<Start>, Option<Box<Launch>>),
}

impl FollowUps {
    /// Start `effect` of `start`.
    pub(crate) fn apply(start: Start, effect: Effect) -> Self {
        Self(vec![FollowUp::Apply(Box::new(start), effect)])
    }

    /// Fail `start`, whose wrapper did not record its demo in time, with
    /// what the place of `launch` shows.
    pub(crate) fn time_out(start: Start, launch: Option<Box<Launch>>) -> Self {
        Self(vec![FollowUp::TimeOut(Box::new(start), launch)])
    }

    /// These and `more`.
    pub(crate) fn and(mut self, more: Self) -> Self {
        self.0.extend(more.0);
        self
    }

    /// Whether they start nothing, which tests read.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Demos {
    /// Run `follow_ups`, under the operation guard the caller holds since
    /// before their transaction; a failure is logged, since what they
    /// follow committed.
    pub(crate) async fn follow_up(&self, daemon: &dyn Daemon, follow_ups: FollowUps) {
        for follow_up in follow_ups.0 {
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
                    if let Err(error) = self.time_out(&start.launch, error).await {
                        log!("demo {}: {error:#}", start.name);
                    }
                }
            }
        }
    }
}
