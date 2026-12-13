use super::displaced::Staging;
use super::{Layout, OUTPUTS, Snapshot, builds::Plan, starts::decide};
use crate::{Repositories, daemon::Daemon};
use activity::Activity;
use anyhow::{Context as _, Result, ensure};
use eligibility::check_outputs;
use measure::Listing;
use shoal_core::process::DirectoryUsers;
use shoal_daemon_base::{callers::Caller, log};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    cleanup::{OutputCleanup, OutputOutcome, OutputSkip as Skip},
    model::{Repository, Space, Workspace},
    state::WorkspaceState,
};
use std::{collections::HashMap, sync::Arc};

mod activity;
mod eligibility;
mod measure;
mod times;

struct Inspection<'a> {
    activity: &'a Activity,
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
    files: Listing,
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
            repositories: request.repositories,
            snapshots: HashMap::new(),
            users: DirectoryUsers::default(),
        };
        let plans = self
            .plan_outputs(daemon, &mut inspection, request.spaces, request.named)
            .await;
        let mut reports = Vec::new();
        for mut plan in plans {
            if !request.dry_run
                && let OutputOutcome::Reset { bytes } = plan.report.outcome
            {
                plan.report.outcome = self
                    .reset_outputs(daemon, &plan, &activity, &inspection.snapshots, bytes)
                    .await
                    .unwrap_or_else(failed);
            }
            reports.push(plan.report);
        }
        reports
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
        let Some(repo) = inspection
            .repositories
            .iter()
            .find(|repo| repo.id == ws.repository.id)
        else {
            return Ok(OutputOutcome::Skipped(Skip::NoSnapshot));
        };
        let activity = inspection.activity;
        let snapshots = &mut inspection.snapshots;
        if let Some(reason) = activity.busy(&self.store.state(), ws, WorkspaceState::Ready) {
            return Ok(OutputOutcome::Skipped(reason));
        }
        let slot = self.seeds.slot(&repo.id);
        let _reading = slot.snapshot().read().await;
        let layout = Layout::of(repo);
        if let std::collections::hash_map::Entry::Vacant(entry) = snapshots.entry(repo.id.clone()) {
            entry.insert(SnapshotFiles::read(&layout).await?);
        }
        let Some(seed) = &snapshots[&repo.id] else {
            return Ok(OutputOutcome::Skipped(Skip::NoSnapshot));
        };
        if let Some(reason) = self.incompatible(daemon, repo, ws, &seed.snapshot).await? {
            return Ok(OutputOutcome::Skipped(reason));
        }
        if let Some(reason) = activity.process(&inspection.users, ws).await? {
            return Ok(OutputOutcome::Skipped(reason));
        }
        let files = Listing::read(ws.path.clone(), seed.snapshot.paths.clone()).await?;
        Ok(OutputOutcome::Reset {
            bytes: files.bytes_beyond(&seed.files),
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

    async fn reset_outputs(
        &self,
        daemon: &dyn Daemon,
        plan: &Planned,
        activity: &Activity,
        snapshots: &HashMap<RepositoryId, Option<SnapshotFiles>>,
        bytes: u64,
    ) -> Result<OutputOutcome> {
        let ws = plan.workspace.as_ref().context("reset needs a workspace")?;
        let seed = snapshots
            .get(&ws.repository.id)
            .and_then(Option::as_ref)
            .context("reset needs a seed snapshot")?;
        let slot = self.seeds.slot(&ws.repository.id);
        let _reset = slot.reset.lock().await;
        let _reading = slot.snapshot().read().await;
        let layout = &seed.layout;
        layout.ensure_owned()?;
        let staging = Staging::of(layout);
        staging.purge().await?;
        ensure!(
            Snapshot::open(layout)?.as_ref() == Some(seed.snapshot.as_ref()),
            "seed changed during cleanup, retry the reset"
        );
        let result = self
            .install_outputs(daemon, seed, ws, activity, &staging, bytes)
            .await;
        staging.purge().await?;
        result
    }

    async fn install_outputs(
        &self,
        daemon: &dyn Daemon,
        seed: &SnapshotFiles,
        ws: &Workspace,
        activity: &Activity,
        staging: &Staging,
        bytes: u64,
    ) -> Result<OutputOutcome> {
        let slot = self.seeds.slot(&ws.repository.id);
        let layout = &seed.layout;
        let destination = staging.prepare(&seed.snapshot.paths)?;
        self.stage_outputs(
            &slot,
            layout,
            &seed.snapshot,
            &destination,
            &seed.snapshot.paths,
        )
        .await?;
        let worktrees = daemon.worktrees();
        let reservation = worktrees
            .reserve_lifecycle(&ws.id, WorkspaceState::Updating)
            .await?;
        let result = if reservation.previous() == WorkspaceState::Ready {
            self.install_reserved(seed, ws, activity, staging, bytes)
                .await
        } else {
            Ok(OutputOutcome::Skipped(Skip::NotReady))
        };
        worktrees
            .release_lifecycle(reservation, ws.error.clone())
            .await?;
        result
    }

    async fn install_reserved(
        &self,
        seed: &SnapshotFiles,
        ws: &Workspace,
        activity: &Activity,
        staging: &Staging,
        bytes: u64,
    ) -> Result<OutputOutcome> {
        if let Some(reason) = activity.busy(&self.store.state(), ws, WorkspaceState::Updating) {
            return Ok(OutputOutcome::Skipped(reason));
        }
        let layout = &seed.layout;
        if let Some(reason) = check_outputs(layout, &ws.path, &seed.snapshot.paths).await? {
            return Ok(OutputOutcome::Skipped(reason));
        }
        let changed = match eligibility::inputs(&ws.path, &seed.snapshot).await? {
            Ok(changed) => changed,
            Err(reason) => return Ok(OutputOutcome::Skipped(reason)),
        };
        if let Some(reason) = activity.process(&DirectoryUsers::default(), ws).await? {
            return Ok(OutputOutcome::Skipped(reason));
        }
        let swap = activity::Swap {
            workspace: ws.clone(),
            staging: staging.clone(),
            snapshot: seed.snapshot.clone(),
            bytes,
        };
        let activity = activity.clone();
        seed.snapshot
            .install_reset(&ws.path, changed, async move || {
                self.store.write(move |tx| activity.apply(tx, swap)).await
            })
            .await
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
    async fn read(layout: &Layout) -> Result<Option<Self>> {
        let Some(snapshot) = Snapshot::open(layout)? else {
            return Ok(None);
        };
        layout.ensure_owned()?;
        if snapshot.paths.is_empty() {
            return Ok(None);
        }
        let files = Listing::read(layout.snapshot().join(OUTPUTS), snapshot.paths.clone()).await?;
        Ok(Some(Self {
            snapshot: Arc::new(snapshot),
            files,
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
