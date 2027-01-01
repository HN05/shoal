use std::{sync::Arc, time::Duration};

use tokio::time::Instant;

use super::{Manager, log};
use shoal_daemon_base::jobs::JobStop;
use shoal_power::sleep::{PowerEvent, PowerEvents, connect};

/// Lets the hold drop before the platform gives up waiting for it.
const MARGIN: Duration = Duration::from_secs(1);

/// Leaves time for the hub's sleep notice after the hand-over.
const HANDOVER_SHARE: f64 = 0.75;

pub(super) async fn run(manager: Arc<Manager>) {
    if let Some(events) = connect(&manager.host).await {
        follow(&manager, events).await;
        log!("sleep lock: the platform stopped announcing sleep");
    }
}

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

async fn prepare_for_sleep(manager: &Arc<Manager>, deadline: Instant) {
    log!("sleep lock: the machine goes to sleep");
    manager.agents.machine_asleep(true);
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

fn handover_deadline(deadline: Instant) -> Instant {
    let now = Instant::now();
    now + deadline
        .saturating_duration_since(now)
        .mul_f64(HANDOVER_SHARE)
}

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
