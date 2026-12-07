//! Put idle agents to sleep within seconds of their wait for the user
//! ending, which the cleanup sweep's pace would stretch, and at once when
//! admission displaced one for higher-ranked work.
use std::{sync::Arc, time::Duration};

use super::{
    Manager,
    cleanup::{LoggedFailures, SweepFailures},
    log,
};
use crate::time::UnixTime;

/// How often Shoal looks for idle agents to put to sleep.
const SWEEP_INTERVAL: Duration = Duration::from_secs(3);

pub(super) async fn run(manager: Arc<Manager>) {
    let mut logged = LoggedFailures::default();
    loop {
        tokio::select! {
            _ = tokio::time::sleep(SWEEP_INTERVAL) => {}
            _ = manager.agents.agents_displaced() => {}
        }
        let _operation = manager.gates.background_pass().await;
        manager
            .slow_record
            .pass("idle sleep", sweep(&manager, &mut logged))
            .await;
    }
}

/// Put the idle agents to sleep, and record how that went.
async fn sweep(manager: &Manager, logged: &mut LoggedFailures) {
    let mut failures = SweepFailures::default();
    let stopped = manager
        .agents
        .stop_idle_agents(manager, UnixTime::now())
        .await;
    failures.step("idle agents", stopped);
    let result = failures.into_result();
    if let Some(failed) = logged.new_failures(&result) {
        log!("idle sleep: {failed}");
    }
    manager.spaces.record_idle_sleep(manager, result).await;
}
