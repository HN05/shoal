//! Start a new workspace from its repository's seed snapshot, and give up
//! the outputs it took from there when it goes.
use std::{collections::HashSet, path::Path};

use anyhow::Result;
use shoal_core::{
    config::Effective,
    fsutil::{
        off_runtime,
        subvolume::{self, Btrfs},
    },
};
use shoal_daemon_base::{log, notifications::About, seed_starts::SeedStart};
use shoal_git as git;
use shoal_protocol::model::{Repository, Workspace};

use self::choice::Fit;
use super::{
    Layout, Snapshot, build,
    builds::Plan,
    image::{Fetch, SeedPlace},
    state::SeedSlot,
};
use crate::{Repositories, daemon::Daemon};

mod choice;
pub(super) mod decide;

impl Repositories {
    /// Start a new worktree from its repository's seed snapshot, as `start`
    /// says, when the worktree's own settings may use the build that made
    /// it. The caller holds the workspace's creation claim and not the repository's
    /// Git gate.
    pub async fn apply_seed(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        settings: &Effective,
        start: SeedStart,
    ) {
        let layout = Layout::of(repo);
        let started = async {
            let Some(plan) =
                (self.workspace_plan(daemon, repo, &layout, workspace, settings)).await?
            else {
                return Ok(());
            };
            if start == SeedStart::AfterPendingBuild
                && !self.await_seed_build(daemon, repo, workspace, &plan).await
            {
                return Ok(());
            }
            let slot = self.seeds.slot(&repo.id);
            let _snapshot = slot.snapshot().read().await;
            let snapshots = self.snapshots(&layout).await?;
            if snapshots.is_empty() {
                return Ok(());
            }
            layout.ensure_owned()?;
            let Some(chosen) = choose_snapshot(workspace, &plan, snapshots).await else {
                return Ok(());
            };
            let paths = &plan.settings.paths;
            self.start_from_snapshot(&slot, &layout, &chosen, &workspace.path, paths)
                .await
        };
        if let Err(error) = started.await {
            let about = About::space(&workspace.name, &workspace.id);
            let message = format!("Workspace starts without the seed build: {error:#}");
            self.alert_seed_failed(daemon, about, message).await;
        }
    }

    /// The seed `workspace`, under `settings`, would start from: one built
    /// on the host, or for a CI job that runs in the workspace's containers,
    /// one built in the image the seed builds in. `None` when it starts
    /// without one, such as for a job in containers where no seed builds in
    /// an image.
    pub(super) async fn workspace_plan(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        layout: &Layout,
        workspace: &Workspace,
        settings: &Effective,
    ) -> Result<Option<Plan>> {
        if !daemon
            .job_workspaces()
            .job_in_workspace_containers(&workspace.id)
        {
            return Plan::new(repo, layout, settings, None).await;
        }
        let unseeded = match (self.seed_image(daemon, &repo.id, settings, Fetch::Local)).await? {
            SeedPlace::Image(image) => return Plan::new(repo, layout, settings, Some(image)).await,
            SeedPlace::Host => "no seed builds in an image here",
            SeedPlace::Unavailable => "the seed's image is unavailable here",
        };
        log!(
            "{} starts without the seed: its job runs in containers, and {unseeded}",
            workspace.name
        );
        Ok(None)
    }

    /// Give the new `worktree` the `chosen` snapshot's outputs among
    /// `paths`: the spare's, which the spare task then replaces, or else a
    /// clone of them. The caller reads the snapshot under `slot`.
    async fn start_from_snapshot(
        &self,
        slot: &SeedSlot,
        layout: &Layout,
        chosen: &Chosen,
        worktree: &Path,
        paths: &[String],
    ) -> Result<()> {
        let snapshot = &chosen.snapshot;
        let outputs = self
            .stage_outputs(slot, layout, snapshot, worktree, paths)
            .await?;
        if outputs.is_empty() {
            return Ok(());
        }
        snapshot.date_new_worktree(worktree, &chosen.changed)
    }

    pub(super) async fn stage_outputs(
        &self,
        slot: &SeedSlot,
        layout: &Layout,
        snapshot: &Snapshot,
        worktree: &Path,
        paths: &[String],
    ) -> Result<Vec<String>> {
        let spare = match snapshot.is_current(layout) {
            true => {
                let _taking = slot.spare().lock().await;
                snapshot.take_spare(layout, worktree, paths)?
            }
            false => None,
        };
        Ok(match spare {
            Some(taken) => {
                self.seeds.want_spare();
                taken
            }
            None => snapshot.clone_outputs(worktree, paths).await?,
        })
    }

    /// Destroy the subvolumes among the seed outputs `workspace`'s settings
    /// name, which a worktree started from the seed holds, so removing the
    /// worktree need not delete their files one by one. An output holding a
    /// tracked file stays, so Git still finds a clean worktree clean, and
    /// settings or files it cannot read leave every output to that delete.
    pub async fn destroy_seed_outputs(&self, daemon: &dyn Daemon, workspace: &Workspace) {
        self.seeds.forget_preparing(&workspace.id);
        let Ok(settings) = self.workspace_settings(daemon, workspace).await else {
            return;
        };
        let presets = settings.setup.presets.as_deref().unwrap_or_default();
        let outputs = build::outputs(&settings.setup.seed, presets);
        let Ok(outputs) = git::seed::untracked_outputs(&workspace.path, &outputs).await else {
            return;
        };
        let root = workspace.path.clone();
        let destroyed = off_runtime::run(move || {
            subvolume::destroy_outputs(&Btrfs, &root, &outputs);
            Ok(())
        });
        let _ = destroyed.await;
    }
}

/// A snapshot a new worktree starts from, with the files its commit
/// differs in from the worktree's.
struct Chosen {
    snapshot: Snapshot,
    changed: HashSet<String>,
}

/// The snapshot among `snapshots`, current first, that best fits the new
/// worktree of `workspace` under `plan`, as [`choice::best`] ranks those
/// its settings may use and whose commit the repository has. Logs the
/// choice, or why there is none.
async fn choose_snapshot(
    workspace: &Workspace,
    plan: &Plan,
    snapshots: Vec<Snapshot>,
) -> Option<Chosen> {
    let compatible = match compatible(plan, snapshots) {
        Ok(compatible) => compatible,
        Err(differences) => {
            log_settings_differ(workspace, &differences);
            return None;
        }
    };
    let mut known = with_changes(&workspace.path, compatible).await;
    let fits: Vec<_> = (known.iter())
        .map(|chosen| Fit::of(&plan.settings.build, &chosen.changed))
        .collect();
    let Some((index, fit)) = choice::best(&fits) else {
        log!(
            "{} starts without the seed: no snapshot's commit is known",
            workspace.name
        );
        return None;
    };
    let chosen = known.swap_remove(index);
    let commit = &chosen.snapshot.commit;
    log!(
        "{} starts from the seed built at {commit}: {fit}",
        workspace.name
    );
    Some(chosen)
}

/// The `snapshots` whose settings a worktree under `plan` may use, in
/// their order, or else how the first of them differs.
fn compatible(
    plan: &Plan,
    snapshots: Vec<Snapshot>,
) -> Result<Vec<Snapshot>, Vec<decide::Difference>> {
    let mut first_differences = None;
    let mut compatible = Vec::new();
    for snapshot in snapshots {
        let differences = decide::differences(&plan.settings, &snapshot.settings);
        if differences.is_empty() {
            compatible.push(snapshot);
        } else if first_differences.is_none() {
            first_differences = Some(differences);
        }
    }
    match first_differences {
        Some(differences) if compatible.is_empty() => Err(differences),
        _ => Ok(compatible),
    }
}

/// Each of `snapshots`, in their order, with the files its commit differs
/// in from `worktree`'s HEAD, leaving out those whose commit the
/// repository lost.
async fn with_changes(worktree: &Path, snapshots: Vec<Snapshot>) -> Vec<Chosen> {
    let mut known = Vec::new();
    for snapshot in snapshots {
        let commit = snapshot.commit.as_str();
        if let Ok(changed) = git::seed::changed_between(worktree, commit, "HEAD").await {
            known.push(Chosen { snapshot, changed });
        }
    }
    known
}

/// Log that `workspace` starts without the seed because of `differences`.
fn log_settings_differ(workspace: &Workspace, differences: &[decide::Difference]) {
    let parts: Vec<_> = differences.iter().map(ToString::to_string).collect();
    log!(
        "{} starts without the seed: its settings differ in {}",
        workspace.name,
        parts.join("; ")
    );
}

#[cfg(test)]
mod tests;
