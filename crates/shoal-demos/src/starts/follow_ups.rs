use shoal_protocol::demos::Launch;

use super::decide::{Effect, Failure};
use super::records::Start;
use crate::{Demos, daemon::Daemon, log};

#[must_use = "a transition's effects start only through `Demos::follow_up`"]
#[derive(Default)]
pub(crate) struct FollowUps(Vec<FollowUp>);

enum FollowUp {
    Apply(Box<Start>, Effect),
    TimeOut(Box<Start>, Option<Box<Launch>>),
}

impl FollowUps {
    pub(crate) fn apply(start: Start, effect: Effect) -> Self {
        Self(vec![FollowUp::Apply(Box::new(start), effect)])
    }

    pub(crate) fn time_out(start: Start, launch: Option<Box<Launch>>) -> Self {
        Self(vec![FollowUp::TimeOut(Box::new(start), launch)])
    }

    pub(crate) fn and(mut self, more: Self) -> Self {
        self.0.extend(more.0);
        self
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Demos {
    /// The caller holds the operation guard since before their transaction.
    /// What they follow committed, so a failure is only logged. Returns the
    /// launches whose time-out the store refused.
    pub(crate) async fn follow_up(
        &self,
        daemon: &dyn Daemon,
        follow_ups: FollowUps,
    ) -> Vec<String> {
        let mut refused = Vec::new();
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
                        refused.push(start.launch);
                    }
                }
            }
        }
        refused
    }
}
