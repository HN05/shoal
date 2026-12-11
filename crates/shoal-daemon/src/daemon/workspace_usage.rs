//! The sampler of what each space's processes and containers use.
use std::sync::Arc;

use shoal_spaces::workspace_usage::{CONTAINER_READ_LIMIT, SAMPLE_INTERVAL, sample};

use super::{Manager, work_memory::UnreadContainers};

pub(super) async fn run(manager: Arc<Manager>) {
    let mut unread = UnreadContainers::default();
    let usage = &manager.spaces.usage;
    let owner = manager.container_owner();
    loop {
        let sampled = async {
            let tracked = usage.with_workspaces(|usages| usages.tracked());
            let oneshots = manager.gate.unfinished_runs();
            let job_hosts = manager.runner.container_job_hosts();
            let (sample, containers) = tokio::join!(
                sample(&manager.store, &manager.inventories, tracked, oneshots),
                (manager.leases).container_usage(CONTAINER_READ_LIMIT, &owner, &job_hosts)
            );
            let missed = usage.with_workspaces(|usages| usages.record(sample, containers));
            unread.observe(&manager, missed).await;
        };
        manager.slow_record.pass("workspace usage", sampled).await;
        tokio::select! {
            () = manager.leases.containers_started() => {}
            () = tokio::time::sleep(SAMPLE_INTERVAL) => {}
        }
    }
}
