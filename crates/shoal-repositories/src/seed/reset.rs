use super::displaced::Staging;
use super::{Layout, OUTPUTS, Snapshot, builds::warmed_caches, starts::decide, state::SeedKey};
use crate::{Repositories, daemon::Daemon};
use activity::Activity;
pub(super) use activity::check_commands;
use anyhow::Result;
use eligibility::check_outputs;
use measure::Listing;
use shoal_core::fsutil::off_runtime;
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
mod manual;
mod measure;
mod measurements;
mod purge;

pub use disk::DiskResets;
pub use manual::{OutputMode, OutputRequest};
pub use measurements::Measurements;

struct Inspection<'a> {
    activity: &'a Activity,
    measurements: &'a mut Measurements,
    repositories: &'a [Repository],
    snapshots: HashMap<SeedKey, Option<SnapshotFiles>>,
}

/// The reset of one copy cache's outputs in one workspace.
struct Planned {
    report: OutputCleanup,
    workspace: Option<Workspace>,
}

impl Planned {
    fn seed(&self) -> Option<SeedKey> {
        let ws = self.workspace.as_ref()?;
        Some(SeedKey::new(
            &ws.repository.id,
            self.report.cache.as_deref()?,
        ))
    }
}

struct SnapshotFiles {
    layout: Layout,
    snapshot: Arc<Snapshot>,
    files: Option<Listing>,
}

impl Repositories {
    async fn apply_reset(
        &self,
        daemon: &dyn Daemon,
        mut plan: Planned,
        activity: &Activity,
        snapshots: &HashMap<SeedKey, Option<SnapshotFiles>>,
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
            let caches = match &workspace {
                Some(ws) => self.copied_caches(daemon, ws).await,
                None => Ok(Vec::new()),
            };
            let caches = match caches {
                Ok(caches) if caches.is_empty() => vec![None],
                Ok(caches) => caches.into_iter().map(Some).collect(),
                Err(error) => {
                    plans.push(Planned {
                        report: OutputCleanup {
                            id: space.id,
                            space: space.name,
                            cache: None,
                            outcome: failed(error),
                        },
                        workspace,
                    });
                    continue;
                }
            };
            for cache in caches {
                let outcome = self
                    .inspect_outputs(daemon, workspace.as_ref(), cache.as_deref(), inspection)
                    .await
                    .unwrap_or_else(failed);
                plans.push(Planned {
                    report: OutputCleanup {
                        id: space.id.clone(),
                        space: space.name.clone(),
                        cache,
                        outcome,
                    },
                    workspace: workspace.clone(),
                });
            }
        }
        order(&mut plans, named);
        plans
    }

    /// The warmed copy caches that keep paths in the workspace's worktree, which
    /// it started from or its commands take.
    async fn copied_caches(&self, daemon: &dyn Daemon, ws: &Workspace) -> Result<Vec<String>> {
        let settings = self.workspace_settings(daemon, ws).await?;
        Ok((warmed_caches(&settings))
            .filter(|(name, cache, _)| {
                cache.is_copy() && !cache.paths.is_empty() && settings.worktrees_take(name)
            })
            .map(|(name, ..)| name.to_owned())
            .collect())
    }

    async fn inspect_outputs(
        &self,
        daemon: &dyn Daemon,
        workspace: Option<&Workspace>,
        cache: Option<&str>,
        inspection: &mut Inspection<'_>,
    ) -> Result<OutputOutcome> {
        let Some(ws) = workspace else {
            return Ok(OutputOutcome::Skipped(Skip::NoWorktree));
        };
        let Some(cache) = cache else {
            return Ok(OutputOutcome::Skipped(Skip::NoSnapshot));
        };
        let disk = inspection.activity.for_disk_space();
        let check = self.inspect_workspace(daemon, (ws, cache), inspection);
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
        (ws, cache): (&Workspace, &str),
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
        if let Err(reason) = activity.check(&self.store.state(), ws, WorkspaceState::Ready) {
            return Ok(OutputOutcome::Skipped(reason));
        }
        let key = SeedKey::new(&repo.id, cache);
        let slot = self.seeds.slot(&key);
        let _reading = slot.read_snapshot().await;
        if let std::collections::hash_map::Entry::Vacant(entry) = snapshots.entry(key.clone()) {
            let layout = Layout::of(repo, cache);
            entry.insert(off_runtime::run(move || SnapshotFiles::read(&layout)).await?);
        }
        let Some(seed) = snapshots.get_mut(&key).and_then(Option::as_mut) else {
            return Ok(OutputOutcome::Skipped(Skip::NoSnapshot));
        };
        if let Some(reason) = self.incompatible(daemon, repo, ws, seed).await? {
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
        seed: &SnapshotFiles,
    ) -> Result<Option<Skip>> {
        let (layout, snapshot) = (&seed.layout, &*seed.snapshot);
        daemon.worktrees().ensure_movable_workspace(ws).await?;
        let settings = self.workspace_settings(daemon, ws).await?;
        let Some(plan) = (self.workspace_plan(daemon, repo, layout, ws, &settings)).await? else {
            return Ok(Some(Skip::Settings(vec!["build".into()])));
        };
        let differences = decide::differences(&plan.settings, &snapshot.settings);
        if !differences.is_empty() {
            return Ok(Some(Skip::Settings(
                differences.iter().map(ToString::to_string).collect(),
            )));
        }
        if let Some(reason) = check_outputs(layout, &ws.path, &snapshot.paths).await? {
            return Ok(Some(reason));
        }
        Ok(eligibility::inputs(&ws.path, snapshot).await?.err())
    }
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
