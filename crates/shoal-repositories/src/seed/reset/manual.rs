use super::{Activity, Daemon, Inspection, Measurements, Planned, Repositories, SnapshotFiles};
use anyhow::{Context as _, Result, ensure};
use shoal_core::{fsutil::off_runtime, process::DirectoryUsers};
use shoal_daemon_base::callers::Caller;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    cleanup::{OutputCleanup, OutputOutcome, OutputTarget, OutputTargets},
    model::{Repository, Space},
};
use std::{collections::HashMap, os::unix::fs::MetadataExt};

pub struct OutputRequest<'a> {
    pub spaces: Vec<Space>,
    pub repositories: &'a [Repository],
    pub caller: &'a Caller,
    pub pid: u32,
    pub named: bool,
    pub mode: OutputMode<'a>,
}

pub enum OutputMode<'a> {
    Local { dry_run: bool },
    Preview(&'a mut OutputTargets),
    Confirmed(&'a OutputTargets),
}

impl OutputMode<'_> {
    fn dry_run(&self) -> bool {
        matches!(self, Self::Preview(_) | Self::Local { dry_run: true })
    }

    async fn check(
        &mut self,
        plan: &mut Planned,
        snapshots: &HashMap<RepositoryId, Option<SnapshotFiles>>,
    ) {
        if matches!(self, Self::Local { .. })
            || !matches!(plan.report.outcome, OutputOutcome::Reset { .. })
        {
            return;
        }
        let target = plan.target(snapshots).await;
        let result = target.and_then(|target| self.accept(&plan.report.id, target));
        if let Err(error) = result {
            plan.report.outcome = super::failed(error);
        }
    }

    fn accept(&mut self, id: &shoal_ids::space_ids::SpaceId, target: OutputTarget) -> Result<()> {
        match self {
            Self::Preview(targets) => {
                targets.insert(id.clone(), target);
            }
            Self::Confirmed(targets) => ensure!(
                targets.get(id) == Some(&target),
                "output targets changed since preview. Preview cleanup again"
            ),
            Self::Local { .. } => unreachable!(),
        }
        Ok(())
    }
}

impl Planned {
    async fn target(
        &self,
        snapshots: &HashMap<RepositoryId, Option<SnapshotFiles>>,
    ) -> Result<OutputTarget> {
        let ws = self.workspace.as_ref().context("reset needs a workspace")?;
        let seed = snapshots
            .get(&ws.repository.id)
            .and_then(Option::as_ref)
            .context("reset needs a seed snapshot")?;
        let path = ws.path.clone();
        let metadata = off_runtime::run_io(move || path.metadata()).await?;
        Ok(OutputTarget {
            worktree: ws.repository.worktree.id.clone(),
            path: ws.path.clone(),
            device: metadata.dev(),
            outputs: seed.snapshot.paths.clone(),
        })
    }
}

impl Repositories {
    pub async fn cleanup_outputs(
        &self,
        daemon: &dyn Daemon,
        mut request: OutputRequest<'_>,
    ) -> Vec<OutputCleanup> {
        let activity = Activity::new(request.caller, request.pid, self.records.clone());
        let mut inspection = Inspection {
            activity: &activity,
            measurements: &mut Measurements::default(),
            repositories: request.repositories,
            snapshots: HashMap::new(),
            users: DirectoryUsers::default(),
        };
        let plans = self
            .plan_outputs(daemon, &mut inspection, request.spaces, request.named)
            .await;
        let mut reports = Vec::new();
        for mut plan in plans {
            request.mode.check(&mut plan, &inspection.snapshots).await;
            reports.push(if request.mode.dry_run() {
                plan.report
            } else {
                self.apply_reset(daemon, plan, &activity, &inspection.snapshots)
                    .await
            });
        }
        reports
    }
}
