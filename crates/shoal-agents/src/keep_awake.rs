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

fn log_lock(level: KeepAwake, lock: Lock, contributions: Option<&Contributions>) {
    match contributions {
        Some(contributions) => {
            log!("keep awake: {lock} under \"{level}\", for {contributions}");
        }
        None => log!("keep awake: {lock} under \"{level}\""),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    Turns,
    TurnsAndWatches,
}

/// `None` when the contributions are unreadable and the current hold should
/// stay.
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

pub struct Applied(pub(crate) watch::Sender<Option<Applying>>);

impl Default for Applied {
    fn default() -> Self {
        Self(watch::Sender::new(None))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Applying {
    pub(crate) generation: Option<u64>,
    pub(crate) lock: Lock,
}

impl Agents {
    fn applied(&self, standing: Option<caffeine::Standing>, lock: Lock) {
        let generation = standing.map(caffeine::Standing::generation);
        self.applied
            .0
            .send_replace(Some(Applying { generation, lock }));
    }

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
