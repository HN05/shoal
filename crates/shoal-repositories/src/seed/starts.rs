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
use shoal_git::{
    self as git,
    seed::{Changes, Untracked},
};
use shoal_protocol::model::{Repository, Workspace};

use self::choice::Fit;
use super::{
    Cloned, Layout, Snapshot,
    builds::Plan,
    date_new_worktree,
    image::{Fetch, SeedPlace},
    state::SeedSlot,
    waits::demands_of,
};
use crate::{Repositories, daemon::Daemon};

mod choice;
pub(super) mod decide;

impl Repositories {
    /// Each warmed cache's outputs, from a snapshot whose build the worktree's
    /// own settings may use, independently of the others. The caller holds
    /// the workspace's creation claim and not the repository's Git gate.
    pub async fn apply_seed(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        workspace: &Workspace,
        settings: &Effective,
        start: SeedStart,
    ) {
        let demands = demands_of(&settings.worktree_caches());
        let mut plans = Vec::new();
        for demand in demands {
            let cache = &demand.cache;
            let layout = Layout::of(repo, cache);
            match (self.workspace_plan(daemon, repo, &layout, workspace, settings)).await {
                Ok(Some(plan)) => plans.push((layout, plan, demand)),
                Ok(None) => {}
                Err(error) => {
                    self.alert_start_failed(daemon, workspace, cache, error)
                        .await
                }
            }
        }
        // A stopped wait starts the worktree without any warmed cache.
        if start == SeedStart::AfterPendingBuild {
            let needed: Vec<_> = (plans.iter())
                .map(|(_, plan, demand)| (plan, demand.clone()))
                .collect();
            if !(self.await_seed_builds(daemon, repo, workspace, &needed)).await {
                return;
            }
        }
        if plans.is_empty() {
            return;
        }
        // Listed before any cache's outputs arrive, so none counts as a change
        // for the caches after it.
        let untracked = match git::seed::untracked(&workspace.path).await {
            Ok(untracked) => untracked,
            Err(error) => {
                let about = About::space(&workspace.name, &workspace.id);
                let message = format!("Workspace starts without its warmed caches: {error:#}");
                return self.alert_seed_failed(daemon, about, message).await;
            }
        };
        let mut took = Vec::new();
        for (layout, plan, _) in &plans {
            match (self.take_seed(repo, layout, plan, workspace, &untracked)).await {
                Ok(Some(chosen)) => took.push(chosen),
                Ok(None) => {}
                Err(error) => {
                    self.alert_start_failed(daemon, workspace, &plan.cache, error)
                        .await;
                }
            }
        }
        if took.is_empty() {
            return;
        }
        let took: Vec<_> = (took.iter())
            .map(|chosen| (&chosen.snapshot, &chosen.changed))
            .collect();
        let root = workspace.path.clone();
        if let Err(error) = date_new_worktree(&root, &took) {
            let about = About::space(&workspace.name, &workspace.id);
            let message = format!("Workspace's tracked files keep their times: {error:#}");
            self.alert_seed_failed(daemon, about, message).await;
        }
    }

    async fn alert_start_failed(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        cache: &str,
        error: anyhow::Error,
    ) {
        let about = About::space(&workspace.name, &workspace.id);
        let message = format!("Workspace starts without the warmed {cache}: {error:#}");
        self.alert_seed_failed(daemon, about, message).await;
    }

    /// The snapshot the worktree took the outputs of, none when it took none.
    async fn take_seed(
        &self,
        repo: &Repository,
        layout: &Layout,
        plan: &Plan,
        workspace: &Workspace,
        untracked: &Untracked,
    ) -> Result<Option<Chosen>> {
        let slot = self.seed_slot(repo, layout);
        let _snapshot = slot.read_snapshot().await;
        let snapshots = self.snapshots(layout).await?;
        if snapshots.is_empty() {
            return Ok(None);
        }
        layout.ensure_owned()?;
        let Some(chosen) = choose_snapshot(workspace, plan, snapshots, untracked).await else {
            return Ok(None);
        };
        let private = shoal_core::caches::Layout::of(repo)
            .private(&workspace.repository.worktree.id)
            .join(&plan.cache);
        let paths = &plan.settings.outputs.paths;
        let cloned = self
            .stage_outputs(
                &slot,
                layout,
                &chosen.snapshot,
                (&workspace.path, Some(&private)),
                paths,
            )
            .await?;
        Ok((!cloned.is_empty()).then_some(chosen))
    }

    /// For a CI job that runs in the workspace's containers, one built in the
    /// image the seed builds in. `None` when it starts without one, such as for
    /// a job in containers where no seed builds in an image.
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

    /// The spare's paths, which the spare task then replaces, or else a clone
    /// of them, and a clone of the private directory. The caller reads the
    /// snapshot under `slot`.
    pub(super) async fn stage_outputs(
        &self,
        slot: &SeedSlot,
        layout: &Layout,
        snapshot: &Snapshot,
        (worktree, private): (&Path, Option<&Path>),
        paths: &[String],
    ) -> Result<Cloned> {
        let spare = match snapshot.is_current(layout) {
            true => {
                let _taking = slot.spare().lock().await;
                snapshot.take_spare(layout, worktree, paths)?
            }
            false => None,
        };
        let Some(taken) = spare else {
            return snapshot.clone_outputs(worktree, paths, private).await;
        };
        self.seeds.want_spare();
        match snapshot.clone_outputs(worktree, paths, private).await {
            Ok(cloned) => Ok(Cloned {
                paths: taken,
                private: cloned.private,
            }),
            // A worktree starts with the whole of a seed or none of it.
            Err(error) => {
                for path in &taken {
                    super::remove_tree(&worktree.join(path), &[])?;
                }
                Err(error)
            }
        }
    }

    /// So removing the worktree need not delete their files one by one. An
    /// output holding a tracked file stays, so Git still finds a clean worktree
    /// clean, and settings or files it cannot read leave every output to that
    /// delete.
    pub async fn destroy_seed_outputs(&self, daemon: &dyn Daemon, workspace: &Workspace) {
        self.seeds.forget_preparing(&workspace.id);
        let Ok(settings) = self.workspace_settings(daemon, workspace).await else {
            return;
        };
        let outputs: Vec<String> = (settings.caches.values())
            .flat_map(|cache| cache.paths.iter().cloned())
            .collect();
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

pub(super) struct Chosen {
    pub(super) snapshot: Snapshot,
    pub(super) changed: HashSet<String>,
}

/// As [`choice::best`] ranks those its settings may use and whose commit the
/// repository has. Logs the choice, or why there is none.
pub(super) async fn choose_snapshot(
    workspace: &Workspace,
    plan: &Plan,
    snapshots: Vec<Snapshot>,
    untracked: &Untracked,
) -> Option<Chosen> {
    let compatible = match compatible(plan, snapshots) {
        Ok(compatible) => compatible,
        Err(differences) => {
            log_settings_differ(workspace, &plan.cache, &differences);
            return None;
        }
    };
    let Known {
        mut known,
        left_out,
    } = with_changes(&workspace.path, compatible, untracked).await;
    let fits: Vec<_> = (known.iter())
        .map(|chosen| Fit::of(&plan.settings.build, &chosen.changed))
        .collect();
    let Some((index, fit)) = choice::best(&fits) else {
        let reason = left_out.unwrap_or_else(|| "no snapshot fits".to_owned());
        log!(
            "{} starts without the warmed {}: {reason}",
            workspace.name,
            plan.cache
        );
        return None;
    };
    let chosen = known.swap_remove(index);
    let commit = &chosen.snapshot.commit;
    log!(
        "{} starts from the {} warmed at {commit}: {fit}",
        workspace.name,
        plan.cache
    );
    Some(chosen)
}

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

struct Known {
    known: Vec<Chosen>,
    /// Why the first snapshot left out was left out.
    left_out: Option<String>,
}

/// Each snapshot with the paths whose content in the worktree, unsaved files
/// included, differs from its commit. Leaves out those whose changes cannot be
/// listed, as when the repository lost the commit, and those with a changed
/// symlink, submodule or nested repository, which dating cannot reach.
async fn with_changes(worktree: &Path, snapshots: Vec<Snapshot>, untracked: &Untracked) -> Known {
    let mut known = Vec::new();
    let mut left_out = None;
    for snapshot in snapshots {
        let commit = &snapshot.commit;
        let reason =
            match git::seed::changed_since_listing(worktree, commit.as_str(), untracked).await {
                Ok(Changes::Paths(changed)) => {
                    known.push(Chosen { snapshot, changed });
                    continue;
                }
                Ok(Changes::Indirect(path)) => {
                    format!("{path} is a symlink, submodule or nested repository that changed")
                }
                Err(error) => format!("listing the changes since {commit} failed: {error:#}"),
            };
        left_out.get_or_insert(reason);
    }
    Known { known, left_out }
}

/// `snapshot` with the changes the worktree holds now.
pub(super) async fn list_changes(worktree: &Path, snapshot: Snapshot) -> Result<Chosen> {
    let untracked = git::seed::untracked(worktree).await?;
    let Known {
        mut known,
        left_out,
    } = with_changes(worktree, vec![snapshot], &untracked).await;
    known
        .pop()
        .ok_or_else(|| anyhow::anyhow!(left_out.unwrap_or_default()))
}

fn log_settings_differ(workspace: &Workspace, cache: &str, differences: &[decide::Difference]) {
    let parts: Vec<_> = differences.iter().map(ToString::to_string).collect();
    log!(
        "{} starts without the warmed {cache}: its settings differ in {}",
        workspace.name,
        parts.join("; ")
    );
}

#[cfg(test)]
pub(super) mod tests;
