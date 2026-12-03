//! Tell the hub before the machine sleeps, within the time the platform
//! waits for it. `docs/design/hub.md` says what a coming sleep stops.
use std::{sync::Arc, time::Duration};

use tokio::time::Instant;

use super::{Manager, log};
use shoal_daemon_base::jobs::JobStop;
use shoal_power::sleep::{PowerEvent, PowerEvents, connect};

/// The part of a sleep's allowance the daemon leaves the platform, so the
/// hold drops before the platform gives up waiting for it.
const MARGIN: Duration = Duration::from_secs(1);

/// The share of what is left of a sleep's allowance a hand-over before it
/// may take, so the hub's sleep notice still goes out after it.
const HANDOVER_SHARE: f64 = 0.75;

pub(super) async fn run(manager: Arc<Manager>) {
    if let Some(events) = connect().await {
        follow(&manager, events).await;
        log!("sleep lock: the platform stopped announcing sleep");
    }
}

/// Act on each announcement of a sleep or wake until announcements end.
async fn follow(manager: &Arc<Manager>, mut events: impl PowerEvents) {
    while let Some(event) = events.next().await {
        match event {
            PowerEvent::Sleeping { hold, allowance } => {
                let deadline = Instant::now() + allowance.saturating_sub(MARGIN.min(allowance / 5));
                manager
                    .slow_record
                    .pass("sleep", prepare_for_sleep(manager, deadline))
                    .await;
                drop(hold);
            }
            PowerEvent::Woke => manager.slow_record.pass("wake", woke(manager)).await,
        }
    }
}

/// Hold the agent queue, and any lock the keep-awake loop would start,
/// queue running reviews again, under `keep_awake = "handover"` hand the
/// spaces with something to do over within [`HANDOVER_SHARE`] of the time
/// left, and by `deadline` end the running CI jobs to rerun, handing the hub
/// those cut off, and tell the hub that the machine sleeps, then close its
/// link until it wakes.
async fn prepare_for_sleep(manager: &Arc<Manager>, deadline: Instant) {
    log!("sleep lock: the machine goes to sleep");
    manager.agents.machine_asleep(true);
    manager.reviews.stop_to_run_later().await;
    let jobs = end_jobs(manager, deadline);
    let announced = async {
        (manager.agents)
            .hand_over_before_sleep(&**manager, handover_deadline(deadline))
            .await;
        manager.hub.announce_sleep(&**manager, deadline).await;
    };
    tokio::join!(announced, jobs);
    manager.hub.slept();
}

/// End the running CI jobs to rerun, waiting for that until `deadline`; a
/// stop the sleep interrupts goes on once the machine wakes.
async fn end_jobs(manager: &Arc<Manager>, deadline: Instant) {
    let manager = manager.clone();
    let ending = tokio::spawn(async move {
        (manager.runner)
            .stop_jobs_to_rerun(&*manager, JobStop::Sleep)
            .await;
    });
    if tokio::time::timeout_at(deadline, ending).await.is_err() {
        log!("sleep lock: CI jobs were still stopping as the machine went to sleep");
    }
}

/// The deadline of a hand-over before a sleep the platform holds until
/// `deadline`: [`HANDOVER_SHARE`] of the time left.
fn handover_deadline(deadline: Instant) -> Instant {
    let now = Instant::now();
    now + deadline
        .saturating_duration_since(now)
        .mul_f64(HANDOVER_SHARE)
}

/// Open the hub link and the agent queue again once the machine woke,
/// admitting work again after a hand-over before the sleep, and end a
/// caffeine that lasts until then.
async fn woke(manager: &Manager) {
    log!("sleep lock: the machine woke");
    // First, so a caffeine requested while the rest waits on the hub is
    // not the one this wake ends.
    manager.agents.caffeine_woke().await;
    manager.hub.woke();
    manager.agents.machine_asleep(false);
    manager.agents.come_back(manager).await;
}

#[cfg(test)]
mod tests;
