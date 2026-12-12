//! The runner's background passes.
use std::{sync::Arc, time::Duration};

use anyhow::Result;
use tokio::time::Instant;

use super::INTERVAL;
use crate::{Runner, daemon::Daemon, log};

/// How often the forge's waiting jobs are read while one could start.
const POLL_INTERVAL: Duration = Duration::from_secs(10);

pub async fn run(runner: Arc<Runner>, daemon: Arc<dyn Daemon>) {
    let mut config = runner.config.watch();
    let mut reconciled: Option<Instant> = None;
    loop {
        {
            // A daemon update waits for the pass, as for any background
            // operation, and an exit that waits holds it back.
            let _operation = runner.gates.background_pass().await;
            let passed = reconcile_and_pass(&runner, &daemon, &mut reconciled);
            runner.slow_record.pass("runner", passed).await;
        }
        tokio::select! {
            _ = config.changed() => {
                runner.jobs.forget_failures();
                reconciled = None;
            }
            () = runner.jobs.woken() => {}
            _ = tokio::time::sleep(POLL_INTERVAL) => {}
        }
    }
}

/// Reconcile the runners when a setting changed or they are due, then run
/// one pass.
async fn reconcile_and_pass(
    runner: &Arc<Runner>,
    daemon: &Arc<dyn Daemon>,
    reconciled: &mut Option<Instant>,
) {
    let changed = runner.jobs.take_changed();
    if changed {
        // A changed setting deserves a try at once.
        runner.jobs.forget_failures();
    }
    if changed || reconciled.is_none_or(|at| at.elapsed() >= INTERVAL) {
        if let Err(error) = runner.reconcile_runners(&**daemon).await {
            log!("runner: {error:#}");
        }
        *reconciled = Some(Instant::now());
    }
    if let Err(error) = pass(runner, daemon).await {
        log!("runner: {error:#}");
    }
}

async fn pass(runner: &Arc<Runner>, daemon: &Arc<dyn Daemon>) -> Result<()> {
    runner.sample_job_usage(&**daemon).await?;
    runner.record_running_job_containers(&**daemon).await;
    runner.check_job_images(&**daemon).await;
    runner.finish_ended_jobs(&**daemon).await?;
    runner.rerun_stopped_jobs().await?;
    runner.follow_taken_jobs(&**daemon).await?;
    runner.release_idle_runners().await?;
    claim_admitted_jobs(runner, daemon).await?;
    runner.poll_waiting_jobs(&**daemon).await
}

/// Claim each admitted job no claim runs for yet, each in a task of its own
/// that a daemon update waits for, and wake admission once it ends.
async fn claim_admitted_jobs(runner: &Arc<Runner>, daemon: &Arc<dyn Daemon>) -> Result<()> {
    for entry in runner.admitted_jobs(&**daemon).await? {
        let Some(claiming) = runner.begin_claim(&entry.id).await? else {
            continue;
        };
        let (runner, daemon) = (runner.clone(), daemon.clone());
        let operation = runner.gates.owned_operation().await;
        tokio::spawn(async move {
            let _operation = operation;
            runner
                .slow_record
                .pass("job claim", runner.claim_job(&*daemon, &entry))
                .await;
            if let Err(error) = claiming.release().await {
                log!("runner: {error:#}");
            }
            daemon.queue().wake_admission();
        });
    }
    Ok(())
}
