use std::{sync::Arc, time::Duration};

use anyhow::Result;
use tokio::time::Instant;

use super::INTERVAL;
use crate::{Runner, daemon::Daemon, log};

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
    pass(runner, daemon).await;
}

/// A step that fails leaves the rest of the pass to run, so one stuck part
/// keeps no job from ending, starting or being polled.
pub async fn pass(runner: &Arc<Runner>, daemon: &Arc<dyn Daemon>) {
    logged(runner.sample_job_usage(&**daemon).await);
    runner.check_job_images(&**daemon).await;
    logged(runner.finish_ended_jobs(&**daemon).await);
    logged(runner.rerun_stopped_jobs(&**daemon).await);
    logged(runner.follow_taken_jobs(&**daemon).await);
    logged(runner.release_idle_runners().await);
    logged(claim_admitted_jobs(runner, daemon).await);
    logged(runner.poll_waiting_jobs(&**daemon).await);
}

fn logged(step: Result<()>) {
    if let Err(error) = step {
        log!("runner: {error:#}");
    }
}

/// A daemon update waits for each claim's task.
async fn claim_admitted_jobs(runner: &Arc<Runner>, daemon: &Arc<dyn Daemon>) -> Result<()> {
    for entry in runner.admitted_jobs(&**daemon)? {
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
