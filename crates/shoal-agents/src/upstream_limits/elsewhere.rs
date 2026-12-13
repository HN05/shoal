//! Taking the hub's news of the other machines' upstream limits: the limits
//! that newly stand there hold this machine's queue, and their lifts lift
//! this machine's limits.
use std::{fmt::Display, sync::Arc};

use shoal_daemon_base::shared_limits::Elsewhere;
use shoal_protocol::hub::upstream_limits::{LiftedBy, ReportedLift, ReportedLimit};

use super::sharing::{self, merge::Heard};
use super::standing::Key;
use crate::Agents;
use crate::follow_ups::FollowUps;
use crate::log;
use crate::time::UnixTime;

/// Take the hub's news of the other machines' upstream limits as it comes,
/// until the daemon stops.
pub async fn follow(agents: Arc<Agents>, daemon: Arc<dyn crate::daemon::Daemon>) {
    let mut elsewhere = agents.shared_limits.elsewhere();
    loop {
        let machines = elsewhere.borrow_and_update().clone();
        agents.take_elsewhere(&*daemon, &machines).await;
        if elsewhere.changed().await.is_err() {
            return;
        }
    }
}

impl Agents {
    /// Take what the hub told of `machines`' upstream limits: log the
    /// limits that newly stand, lift this machine's limits that a new lift
    /// came after, and let the queue decide again.
    pub(crate) async fn take_elsewhere(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        machines: &Elsewhere,
    ) {
        let now = UnixTime::now();
        let elsewhere = sharing::elsewhere(machines);
        let taken =
            self.change_upstream_limits(now, |limits| limits.take_elsewhere(elsewhere, now));
        for (key, heard) in &taken.limits {
            log!("{}", Reported(key, heard));
        }
        for (key, lift) in taken.lifts {
            self.lift_upstream_limit(daemon, &key, Lifted(&lift), None)
                .await;
        }
        self.follow_up(daemon, FollowUps::wake_queue()).await;
    }
}

/// A limit another machine of the hub met, as the daemon log names it: by
/// its model, upstream and machine, never its account.
struct Reported<'a>(&'a Key, &'a Heard<ReportedLimit>);

impl Display for Reported<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self(key, Heard { machine, value }) = self;
        let model = key.model.as_deref().unwrap_or("an unnamed model");
        let upstream = key.upstream().unwrap_or("its own upstream");
        write!(
            f,
            "upstream limit {} until {} on {model} at {upstream} reported by machine {machine}",
            value.limit,
            value.until.local_seconds(),
        )
    }
}

/// A lift another machine of the hub found, as the daemon log gives it as
/// the reason a limit lifted.
struct Lifted<'a>(&'a Heard<ReportedLift>);

impl Display for Lifted<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Heard { machine, value } = self.0;
        let by = match value.by {
            LiftedBy::Probe => "a probe",
            LiftedBy::Answer => "an agent's request",
        };
        write!(f, "{by} got an answer on machine {machine}")
    }
}
