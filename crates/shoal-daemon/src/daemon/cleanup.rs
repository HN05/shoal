use std::sync::Arc;

use anyhow::Result;
use shoal_protocol::time::UnixTime;
use tokio::time::sleep;

pub use shoal_spaces::cleanup::*;

use super::{Manager, log};
use crate::process::DirectoryUsers;

/// The spaces' stand-in runs the spaces' steps in this order too, so a change
/// to them changes its `sweep`.
pub async fn sweep(manager: &Manager, timers: &mut Timers) -> Result<(), SweepFailures> {
    let spaces = &manager.spaces;
    manager.agents.cleanup_orphan_sessions(manager).await;
    let mut failed = SweepFailures::default();
    let mut step = |name: &str, result: Result<()>| failed.step(name, result);
    step(
        "ownership recheck",
        spaces.recheck_startup_failures(manager).await,
    );
    step(
        "ended executions' leases",
        manager
            .leases
            .release_leases_of_ended_executions(manager)
            .await,
    );
    step(
        "asleep agents' running leases",
        manager.leases.stop_leases_of_long_sleepers(manager).await,
    );
    spaces.begin_grace_pass();
    step("branch observation", observe_branches(manager).await);
    step("completion cleanup", spaces.sweep_completed(manager).await);
    step("PR cleanup", manager.sweep_prs().await);
    step(
        "started removals",
        spaces.retry_started_removals(manager).await,
    );
    step(
        "replicas without a home",
        spaces.end_homeless_replicas(manager).await,
    );
    let users = DirectoryUsers::default();
    step("idle cleanup", sweep_idle(manager, timers, &users).await);
    step(
        "merged cleanup",
        merged::sweep(manager, &mut timers.merged, &users).await,
    );
    step(
        "kept branches",
        kept_branches::sweep(manager, &mut timers.kept_branches).await,
    );
    step(
        "checkpoint expiry",
        spaces.expire_checkpoints(manager).await,
    );
    step("ACP session files", spaces.expire_acp_sessions().await);
    step("result expiry", spaces.expire_results(manager).await);
    step("fetched copies", spaces.expire_fetched(manager).await);
    step("event expiry", manager.expire_events().await);
    step(
        "notification expiry",
        manager.notifications.expire(manager).await,
    );
    step(
        "contributions",
        manager.repositories.sweep_contributions(manager).await,
    );
    step(
        "carried commits",
        spaces.release_unclaimed_carried(manager).await,
    );
    step(
        "proposal files",
        manager.links.sweep_proposal_files(manager).await,
    );
    step(
        "temporary directories",
        spaces.sweep_tmp_dirs(manager).await,
    );
    step("cache copies", spaces.sweep_private_caches(manager).await);
    step(
        "temporary caches",
        manager.repositories.sweep_temporary_caches(manager).await,
    );
    step("release copies", manager.sweep_releases().await);
    step("leftovers", spaces.find_leftovers(manager).await);
    step(
        "change log packing",
        shoal_store::log::pack(&manager.store, UnixTime::now()).await,
    );
    step(
        "change log state entries",
        shoal_store::log::forget_state(&manager.store, UnixTime::now()).await,
    );
    step("free pages", manager.store.release_free_pages().await);
    step("grace periods", spaces.end_unclaimed_grace().await);
    failed.into_result()
}

async fn sweep_and_record(manager: &Manager, timers: &mut Timers, logged: &mut LoggedFailures) {
    let result = sweep(manager, timers).await;
    let failed = logged.new_failures(&result);
    if let Some(failed) = &failed {
        log!("auto cleanup: {failed}");
    }
    manager.spaces.record_sweep(manager, result).await;
    manager.spaces.record_cleanup_run(failed).await;
}

pub async fn run(manager: Arc<Manager>) {
    let mut timers = Timers::default();
    let mut logged = LoggedFailures::default();
    loop {
        {
            let _operation = manager.gates.background_pass().await;
            let swept = sweep_and_record(&manager, &mut timers, &mut logged);
            manager.slow_record.pass("cleanup", swept).await;
        }
        tokio::select! {
            _ = sleep(SWEEP_INTERVAL) => {},
            _ = manager.signals.cleanup_woken() => {},
        }
    }
}
