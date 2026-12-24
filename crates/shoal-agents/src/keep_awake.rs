//! Holding the operating system's sleep inhibitor, or a lock of its lid
//! switch alone, as the `keep_awake` in effect asks. `docs/design/power.md`
//! says why the inhibitor lasts only as long as a pipe the daemon holds open.
use std::{sync::Arc, time::Duration};

use shoal_protocol::{hub::packages::Leaving, keep_awake::KeepAwake};
use tokio::sync::watch;

use crate::{Agents, caffeine, daemon::Daemon, log};

/// Rechecks what the loop does not watch, such as whether this machine
/// hands work over, and retries a failed read.
const SWEEP_INTERVAL: Duration = Duration::from_secs(30);

pub mod contributions;
mod hold;
mod inhibitor;
mod inputs;
#[cfg(any(test, feature = "test-support"))]
pub use inputs::watch as watch_inputs;
mod lock;

use contributions::{Contributions, Following};
use hold::{Hold, lost, update};
pub(crate) use lock::Lock;
use lock::{Wants, wants};

pub async fn run(agents: Arc<Agents>, daemon: Arc<dyn Daemon>) {
    let inhibitor = match agents.host.follows_machine() {
        true => inhibitor::platform,
        false => inhibitor::holding_nothing,
    };
    follow(&agents, &*daemon, inhibitor).await;
}

/// Hold the `inhibitor` as the level in effect and the agents' work ask,
/// from each change of either.
async fn follow(
    agents: &Agents,
    daemon: &dyn Daemon,
    inhibitor: fn(Lock) -> &'static [&'static str],
) {
    let mut work = Following::new(agents);
    let mut reloaded = agents.config.watch();
    let mut presence = agents.presence();
    let mut machine_sleep = agents.machine_sleep();
    let mut caffeine = caffeine::Following::new(agents);
    let mut hold = Hold::default();
    // From here a caffeinate request waits for a pass to apply it.
    agents.applied(None, Lock::None);
    loop {
        reloaded.borrow_and_update();
        let config = agents.config.current();
        let applied = async {
            let caffeinated = caffeine.current(agents).await;
            let level = caffeine::in_effect(config.machine.keep_awake, caffeinated);
            let wants = wants(level, *presence.borrow_and_update());
            let Some(wanted) = wanted(agents, daemon, &mut work, wants).await else {
                return (hold, caffeinated);
            };
            let asleep = *machine_sleep.borrow_and_update();
            let held = hold.lock();
            let hold = update(agents, daemon, hold, (wanted, asleep), &config, inhibitor).await;
            if hold.lock() != held {
                log_lock(level, hold.lock(), work.kept());
            }
            agents.applied(caffeinated, hold.lock());
            (hold, caffeinated)
        };
        let caffeinated;
        (hold, caffeinated) = agents.slow_record.pass("keep awake", applied).await;
        let ended = tokio::select! {
            () = work.changed() => None,
            _ = reloaded.changed() => None,
            _ = presence.changed() => None,
            _ = machine_sleep.changed() => None,
            () = caffeine.changed(caffeinated) => None,
            error = hold.ended() => Some(error),
            () = tokio::time::sleep(SWEEP_INTERVAL) => None,
        };
        if let Some(error) = ended {
            let asleep = *machine_sleep.borrow();
            hold = lost(agents, daemon, (hold, error), config, asleep).await;
        }
    }
}

/// Record that the loop now holds `lock` under `level`, for the spaces
/// that `contributions` names when the level reads them.
fn log_lock(level: KeepAwake, lock: Lock, contributions: Option<&Contributions>) {
    match contributions {
        Some(contributions) => {
            log!("keep awake: {lock} under \"{level}\", for {contributions}");
        }
        None => log!("keep awake: {lock} under \"{level}\""),
    }
}

/// The work of agents that holds the machine awake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    /// An agent working on a turn.
    Turns,
    /// An agent working on a turn, or idle while an open PR whose activity
    /// Shoal delivers to it as its next turn is watched.
    TurnsAndWatches,
}

/// The lock that `wants` asks for, from the contributions `work` keeps, or
/// `None` when they are unreadable and the current hold should stay.
async fn wanted(
    agents: &Agents,
    daemon: &dyn Daemon,
    work: &mut Following,
    wants: Wants,
) -> Option<Lock> {
    let wanted = match wants {
        Wants::Lock(lock) => {
            work.forget();
            return Some(lock);
        }
        Wants::Work(kind) => (work.current(agents).await).map(|work| (work.has(kind), Lock::Full)),
        Wants::LidUntilHandedOver if !daemon.handovers().hands_over(Leaving::Away).await => {
            work.forget();
            return Some(Lock::None);
        }
        Wants::LidUntilHandedOver => {
            (work.current(agents).await).map(|work| (work.has_work_to_hand_over(), Lock::Lid))
        }
    };
    match wanted {
        Ok((true, lock)) => Some(lock),
        Ok((false, _)) => Some(Lock::None),
        Err(error) => {
            log!("keep awake: {error:#}");
            None
        }
    }
}

/// The caffeine generation whose level the keep-awake loop's last pass
/// held the inhibitor for; none while no loop runs.
pub struct Applied(pub(crate) watch::Sender<Option<Applying>>);

impl Default for Applied {
    fn default() -> Self {
        Self(watch::Sender::new(None))
    }
}

/// What a pass of the keep-awake loop applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Applying {
    /// The caffeine that stood; none under the config's level.
    pub(crate) generation: Option<u64>,
    /// The lock it holds.
    pub(crate) lock: Lock,
}

impl Agents {
    /// A pass of the keep-awake loop holds `lock` as `standing` asks.
    fn applied(&self, standing: Option<caffeine::Standing>, lock: Lock) {
        let generation = standing.map(caffeine::Standing::generation);
        self.applied
            .0
            .send_replace(Some(Applying { generation, lock }));
    }

    /// Wait until the keep-awake loop, where one runs, applied the caffeine
    /// `generation` or a later one, or that caffeine no longer stands.
    pub(crate) async fn caffeine_applied(&self, generation: u64) {
        let mut applied = self.applied.0.subscribe();
        // The sender lives as long as `self`, so the wait cannot fail.
        let _ = (applied.wait_for(|applied| match applied {
            None => true,
            Some(applying) => {
                applying.generation >= Some(generation) || !self.caffeine_stands(generation)
            }
        }))
        .await;
    }
}

#[cfg(test)]
mod tests;
