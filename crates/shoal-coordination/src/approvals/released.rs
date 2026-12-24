//! Passing on the requests whose decider ended. Each keeps the record of
//! where its walk goes on until it passes on, so one that cannot pass on,
//! as before the hub link opens after a crash, passes on later.
use std::time::Duration;

use backon::ExponentialBuilder;
use shoal_daemon_base::signals::Wake;

use super::{ApprovalRequest, Released, routing::PassedFrom};
use crate::{Coordination, daemon::Daemon, log};

impl Coordination {
    /// [`super::release_decided_by`] released `released` in the transaction
    /// that ended their decider.
    pub async fn pass_on_released(&self, daemon: &dyn Daemon, released: &Released) {
        let above = &released.above;
        let passed = (released.requests.iter()).map(|request| (request, above));
        if !self.passed_on_all(daemon, passed).await {
            self.signals.wake(Wake::ReleasedRequests.into());
        }
    }

    /// Pass on the requests left released, at once and again whenever a
    /// release leaves some, retrying until each passes on.
    pub async fn keep_passing_on_released(&self, daemon: &dyn Daemon) {
        self.keep_passing_on_released_with(daemon, retries()).await;
    }

    pub(crate) async fn keep_passing_on_released_with(
        &self,
        daemon: &dyn Daemon,
        retries: ExponentialBuilder,
    ) {
        let mut delays = shoal_retry::Delays::new(retries);
        loop {
            if self.pass_on_left_released(daemon).await {
                delays.reset();
                self.signals.released_requests_woken().await;
                continue;
            }
            tokio::select! {
                () = self.signals.released_requests_woken() => delays.reset(),
                () = tokio::time::sleep(delays.take()) => {}
            }
        }
    }

    /// Whether every request left released passed on.
    pub(crate) async fn pass_on_left_released(&self, daemon: &dyn Daemon) -> bool {
        let released = match self.store.read(super::store::released).await {
            Ok(released) => released,
            Err(error) => {
                log!("approvals: released requests not read: {error:#}");
                return false;
            }
        };
        let passed = (released.iter()).filter_map(|request| {
            let above = request.passage.released_above.as_ref()?;
            Some((request, above))
        });
        self.passed_on_all(daemon, passed).await
    }

    async fn passed_on_all<'a>(
        &self,
        daemon: &dyn Daemon,
        released: impl Iterator<Item = (&'a ApprovalRequest, &'a shoal_ids::space_ids::SpaceId)>,
    ) -> bool {
        let mut all = true;
        for (request, above) in released {
            let from = PassedFrom::Released { above };
            if let Err(error) = self.try_pass_on(daemon, request, from).await {
                let number = request.number.approval();
                log!("approval {number} passes on later: {error:#}");
                all = false;
            }
        }
        all
    }
}

/// The hub link may take a while to open after the daemon starts.
fn retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(5))
        .with_max_delay(Duration::from_secs(10 * 60))
        .with_jitter()
}
