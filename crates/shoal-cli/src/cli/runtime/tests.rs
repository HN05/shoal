use std::{
    sync::{
        Arc, Barrier,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use shoal_core::test_support::stalls::guard;
use tokio::{runtime::Runtime, task::spawn_blocking};

use super::{Runs, builder};

const WORKERS: usize = 2;
const BURST: usize = 64;

/// The daemon's runtime, and how many threads it has.
fn daemon_runtime() -> (Runtime, Arc<AtomicUsize>) {
    let threads = Arc::new(AtomicUsize::new(0));
    let (started, stopped) = (threads.clone(), threads.clone());
    let runtime = builder(Runs::Daemon)
        .worker_threads(WORKERS)
        .on_thread_start(move || _ = started.fetch_add(1, Ordering::SeqCst))
        .on_thread_stop(move || _ = stopped.fetch_sub(1, Ordering::SeqCst))
        .build()
        .unwrap();
    (runtime, threads)
}

/// Runs `BURST` blocking jobs, none of which ends before all of them run.
async fn burst() {
    let every_job_runs = Arc::new(Barrier::new(BURST));
    let jobs: Vec<_> = (0..BURST)
        .map(|_| {
            let every_job_runs = every_job_runs.clone();
            spawn_blocking(move || _ = every_job_runs.wait())
        })
        .collect();
    for job in jobs {
        guard("a job of the burst", job).await.unwrap();
    }
}

#[test]
fn light_traffic_lets_the_threads_of_a_burst_retire() {
    let (runtime, threads) = daemon_runtime();
    runtime.block_on(async {
        burst().await;
        guard("the burst's threads to retire", async {
            while threads.load(Ordering::SeqCst) > WORKERS + BURST / 4 {
                spawn_blocking(|| ()).await.unwrap();
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
    });
}

#[test]
fn blocking_jobs_that_wait_for_blocking_jobs_finish() {
    let (runtime, _) = daemon_runtime();
    let handle = runtime.handle().clone();
    runtime.block_on(async {
        let every_job_runs = Arc::new(Barrier::new(BURST));
        let jobs: Vec<_> = (0..BURST)
            .map(|number| {
                let (every_job_runs, handle) = (every_job_runs.clone(), handle.clone());
                spawn_blocking(move || {
                    every_job_runs.wait();
                    handle.block_on(spawn_blocking(move || number)).unwrap()
                })
            })
            .collect();
        for (number, job) in jobs.into_iter().enumerate() {
            assert_eq!(guard("a nested job", job).await.unwrap(), number);
        }
    });
}
