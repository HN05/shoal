use super::{
    Activity, Daemon, Inspection, Measurements, OutputCleanup, OutputOutcome, Planned,
    Repositories, SnapshotFiles, Space,
};
use shoal_daemon_base::log;
use shoal_ids::repository_ids::RepositoryId;
use std::collections::HashMap;

pub struct DiskResets {
    plans: std::vec::IntoIter<Planned>,
    activity: Activity,
    snapshots: HashMap<RepositoryId, Option<SnapshotFiles>>,
}

impl Repositories {
    pub async fn plan_disk_resets(
        &self,
        daemon: &dyn Daemon,
        spaces: Vec<Space>,
        measurements: &mut Measurements,
    ) -> DiskResets {
        if let Err(error) = measurements.refresh(&self.store).await {
            log!("disk space cleanup could not check output measurements: {error:#}");
            *measurements = Measurements::default();
        }
        let activity = Activity::new(None, self.records.clone());
        let mut inspection = Inspection {
            activity: &activity,
            repositories: &self.list(),
            snapshots: HashMap::new(),
            measurements,
        };
        let mut plans = self
            .plan_outputs(daemon, &mut inspection, spaces, false)
            .await;
        plans.retain(|plan| match &plan.report.outcome {
            OutputOutcome::Reset { .. } => true,
            OutputOutcome::Skipped(_) => false,
            OutputOutcome::Failed(error) => {
                log!(
                    "disk space cleanup could not inspect {}: {error}",
                    plan.report.space
                );
                false
            }
        });
        DiskResets {
            plans: plans.into_iter(),
            snapshots: inspection.snapshots,
            activity,
        }
    }

    pub async fn reset_next_output(
        &self,
        daemon: &dyn Daemon,
        resets: &mut DiskResets,
        free: u64,
        target: u64,
    ) -> Option<OutputCleanup> {
        let plan = next(&mut resets.plans, free, target)?;
        Some(
            self.apply_reset(daemon, plan, &resets.activity, &resets.snapshots)
                .await,
        )
    }
}

pub(super) fn next(
    plans: &mut impl Iterator<Item = Planned>,
    free: u64,
    target: u64,
) -> Option<Planned> {
    if free >= target {
        return None;
    }
    plans.next()
}
