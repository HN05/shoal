use super::displaced::Staging;
use super::{Layout, OUTPUTS, Snapshot, builds::Plan, starts::decide};
use crate::{Repositories, daemon::Daemon};
use activity::Activity;
use anyhow::Result;
use eligibility::check_outputs;
use measure::Listing;
use shoal_core::{fsutil::off_runtime, process::DirectoryUsers};
use shoal_daemon_base::{callers::Caller, log};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    cleanup::{OutputCleanup, OutputOutcome, OutputSkip as Skip},
    model::{Repository, Space, Workspace},
    state::WorkspaceState,
};
use std::{collections::HashMap, sync::Arc};

mod activity;
mod disk;
mod eligibility;
mod install;
mod measure;
mod measurements;
mod times;

pub use disk::DiskResets;
pub use measurements::Measurements;

struct Inspection<'a> {
    activity: &'a Activity,
    measurements: &'a mut Measurements,
    repositories: &'a [Repository],
    snapshots: HashMap<RepositoryId, Option<SnapshotFiles>>,
    users: DirectoryUsers,
}

struct Planned {
    report: OutputCleanup,
    workspace: Option<Workspace>,
}

struct SnapshotFiles {
    layout: Layout,
    snapshot: Arc<Snapshot>,
    files: Option<Listing>,
}

impl Repositories {
    pub(super) async fn purge_resets(&self) {
        for repo in self.list() {
            let layout = Layout::of(&repo);
            let slot = self.seeds.slot(&repo.id);
            let _reset = slot.reset.lock().await;
            let _reading = slot.snapshot().read().await;
            if layout.ensure_owned().is_ok()
                && let Err(error) = Staging::of(&layout).purge().await
            {
                log!(
                    "could not purge reset outputs for {}: {error:#}",
                    repo.display_name()
                );
            }
        }
    }

    pub async fn cleanup_outputs(
        &self,
        daemon: &dyn Daemon,
        request: OutputRequest<'_>,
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
        for plan in plans {
            reports.push(if request.dry_run {
                plan.report
            } else {
                self.apply_reset(daemon, plan, &activity, &inspection.snapshots)
                    .await
            });
        }
        reports
    }

    async fn apply_reset(
        &self,
        daemon: &dyn Daemon,
        mut plan: Planned,
        activity: &Activity,
        snapshots: &HashMap<RepositoryId, Option<SnapshotFiles>>,
    ) -> OutputCleanup {
        if let OutputOutcome::Reset { bytes } = plan.report.outcome {
            plan.report.outcome = self
                .reset_outputs(daemon, &plan, activity, snapshots, bytes)
                .await
                .unwrap_or_else(failed);
        }
        plan.report
    }

    async fn plan_outputs(
        &self,
        daemon: &dyn Daemon,
        inspection: &mut Inspection<'_>,
        spaces: Vec<Space>,
        named: bool,
    ) -> Vec<Planned> {
        let mut plans = Vec::new();
        for space in spaces {
            let workspace = space.to_workspace();
            let outcome = self
                .inspect_outputs(daemon, workspace.as_ref(), inspection)
                .await
                .unwrap_or_else(failed);
            plans.push(Planned {
                report: OutputCleanup {
                    id: space.id,
                    space: space.name,
                    outcome,
                },
                workspace,
            });
        }
        order(&mut plans, named);
        plans
    }

    async fn inspect_outputs(
        &self,
        daemon: &dyn Daemon,
        workspace: Option<&Workspace>,
        inspection: &mut Inspection<'_>,
    ) -> Result<OutputOutcome> {
        let Some(ws) = workspace else {
            return Ok(OutputOutcome::Skipped(Skip::NoWorktree));
        };
        let disk = inspection.activity.for_disk_space();
        let check = self.inspect_workspace(daemon, ws, inspection);
        if disk {
            self.file_access
                .checked(&self.notifications, &ws.path, check)
                .await
        } else {
            check.await
        }
    }

    async fn inspect_workspace(
        &self,
        daemon: &dyn Daemon,
        ws: &Workspace,
        inspection: &mut Inspection<'_>,
    ) -> Result<OutputOutcome> {
        let Some(repo) = inspection
            .repositories
            .iter()
            .find(|repo| repo.id == ws.repository.id)
        else {
            return Ok(OutputOutcome::Skipped(Skip::NoSnapshot));
        };
        let activity = inspection.activity;
        let snapshots = &mut inspection.snapshots;
        let wrappers = match activity.idle_wrappers(&self.store.state(), ws, WorkspaceState::Ready)
        {
            Ok(wrappers) => wrappers,
            Err(reason) => return Ok(OutputOutcome::Skipped(reason)),
        };
        let slot = self.seeds.slot(&repo.id);
        let _reading = slot.snapshot().read().await;
        if let std::collections::hash_map::Entry::Vacant(entry) = snapshots.entry(repo.id.clone()) {
            let layout = Layout::of(repo);
            entry.insert(off_runtime::run(move || SnapshotFiles::read(&layout)).await?);
        }
        let Some(seed) = snapshots.get_mut(&repo.id).and_then(Option::as_mut) else {
            return Ok(OutputOutcome::Skipped(Skip::NoSnapshot));
        };
        if let Some(reason) = self.incompatible(daemon, repo, ws, &seed.snapshot).await? {
            return Ok(OutputOutcome::Skipped(reason));
        }
        if let Some(reason) = activity.process(&inspection.users, ws, &wrappers).await? {
            return Ok(OutputOutcome::Skipped(reason));
        }
        Ok(OutputOutcome::Reset {
            bytes: inspection.measurements.bytes(ws, seed).await?,
        })
    }

    async fn incompatible(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        ws: &Workspace,
        snapshot: &Snapshot,
    ) -> Result<Option<Skip>> {
        let layout = Layout::of(repo);
        daemon.worktrees().ensure_movable_workspace(ws).await?;
        let settings = self.workspace_settings(daemon, ws).await?;
        let Some(plan) = Plan::new(repo, &layout, &settings).await? else {
            return Ok(Some(Skip::Settings(vec!["build".into()])));
        };
        let differences = decide::differences(&plan.settings, &snapshot.settings);
        if !differences.is_empty() {
            return Ok(Some(Skip::Settings(
                differences.iter().map(ToString::to_string).collect(),
            )));
        }
        if let Some(reason) = check_outputs(&layout, &ws.path, &snapshot.paths).await? {
            return Ok(Some(reason));
        }
        Ok(eligibility::inputs(&ws.path, snapshot).await?.err())
    }
}

pub struct OutputRequest<'a> {
    pub spaces: Vec<Space>,
    pub repositories: &'a [Repository],
    pub caller: &'a Caller,
    pub pid: u32,
    pub named: bool,
    pub dry_run: bool,
}

impl SnapshotFiles {
    fn read(layout: &Layout) -> Result<Option<Self>> {
        let Some(snapshot) = Snapshot::open(layout)? else {
            return Ok(None);
        };
        layout.ensure_owned()?;
        if snapshot.paths.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            snapshot: Arc::new(snapshot),
            files: None,
            layout: layout.clone(),
        }))
    }
}

fn failed(error: anyhow::Error) -> OutputOutcome {
    OutputOutcome::Failed(format!("{error:#}"))
}

fn order(plans: &mut [Planned], named: bool) {
    for plan in plans.iter_mut() {
        if !named
            && matches!(plan.report.outcome, OutputOutcome::Reset { bytes } if bytes < 1 << 30)
        {
            plan.report.outcome = OutputOutcome::Skipped(Skip::NothingToGain);
        }
    }
    plans.sort_by_key(|plan| {
        std::cmp::Reverse(match plan.report.outcome {
            OutputOutcome::Reset { bytes } => Some(bytes),
            _ => None,
        })
    });
}

#[cfg(test)]
mod tests;
