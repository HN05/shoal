//! The order of one CI run's jobs: those that run in a Shoal workspace
//! start before the run's other jobs, while the order across runs stays.
//! `docs/design/queue.md` gives the reason.
use std::collections::HashMap;

use shoal_protocol::{
    forge::items::reference::ItemRef,
    model::{CONTAINER_LABEL, QueuedJob, WORKSPACE_LABEL},
};

/// A job's place in its run.
#[derive(Debug, Clone)]
pub struct RunPlace {
    pub run: ItemRef,
    /// Whether it goes ahead of the run's other jobs.
    pub leads: bool,
}

impl RunPlace {
    /// The place of `job`, which leads its run when it runs in a Shoal
    /// workspace: it carries `shoal`, and not `docker`, which runs it in
    /// containers.
    pub fn of(job: &QueuedJob) -> Self {
        let carries = |wanted: &str| job.job.labels.iter().any(|label| label == wanted);
        Self {
            run: job.run.url.clone(),
            leads: carries(WORKSPACE_LABEL) && !carries(CONTAINER_LABEL),
        }
    }
}

/// The key each of `jobs` orders by, its own key among other work, dealt
/// out again within each run: the run's leading jobs take its earliest
/// keys, each in its own order, then its other jobs. A run keeps the keys
/// it had, so jobs of other runs and other work keep their place around it.
pub fn lead_within_runs<K: Ord + Clone>(jobs: &[(&RunPlace, K)]) -> Vec<K> {
    let mut runs: HashMap<&ItemRef, Vec<usize>> = HashMap::new();
    for (index, (place, _)) in jobs.iter().enumerate() {
        runs.entry(&place.run).or_default().push(index);
    }
    let mut keys: Vec<K> = jobs.iter().map(|(_, key)| key.clone()).collect();
    for members in runs.into_values() {
        let mut slots: Vec<K> = members.iter().map(|&index| jobs[index].1.clone()).collect();
        slots.sort();
        let mut order = members;
        order.sort_by(|&a, &b| {
            let ((first, a_key), (second, b_key)) = (&jobs[a], &jobs[b]);
            (second.leads.cmp(&first.leads)).then_with(|| a_key.cmp(b_key))
        });
        for (index, slot) in order.into_iter().zip(slots) {
            keys[index] = slot;
        }
    }
    keys
}

#[cfg(test)]
mod tests;
