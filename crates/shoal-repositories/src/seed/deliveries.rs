//! The warmed outputs that work takes into a worktree that exists already: a
//! command into its workspace's, as it starts, and a warming into its seed's.
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::ErrorKind,
    path::Path,
};

use anyhow::{Result, ensure};
use shoal_core::{
    config::{
        Effective,
        repo::{Cache, NeededCache},
    },
    fsutil::{
        off_runtime,
        subvolume::{self, Btrfs},
    },
};
use shoal_daemon_base::log;
use shoal_git::{self as git, seed::changed_between};
use shoal_protocol::{
    model::{Repository, Space, Workspace},
    state::WorkspaceState,
};
use shoal_refs::CommitId;
use shoal_schedule::warmth::Demand;

use super::{
    Layout, Snapshot,
    builds::{Attempt, Interrupted, Plan},
    date_new_worktree,
    displaced::Staging,
    ensure_no_symlink,
    install::{Dates, Listed, while_updating},
    remove_tree,
    reset::Activity,
    starts::{Chosen, choose_snapshot, decide::differences, list_changes},
    state::Build as SeedBuild,
    waits::demands_of,
};
use crate::{Repositories, daemon::Daemon};

impl Repositories {
    /// The `caches` whose warming may bring a command in `space` outputs it
    /// lacks, with the commit it runs at, the default branch's tip where it
    /// has no worktree. A worktree that holds a copy cache's outputs already
    /// goes on with them.
    pub async fn command_demands(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        caches: &[NeededCache],
    ) -> Result<(Vec<Demand>, Option<String>)> {
        let settings = self.space_settings(daemon, space).await?;
        let workspace = match space.to_workspace() {
            Some(ws) => Some((self.repository(&ws.repository.id).await?, ws)),
            None => None,
        };
        let mut demands = demands_of(caches);
        demands.retain(|demand| {
            let cache = settings.caches.get(&demand.cache);
            cache.is_some_and(|cache| match (&workspace, cache.is_copy()) {
                (_, false) => true,
                (None, true) => false,
                (Some((repo, ws)), true) => Destination::of(repo, ws, &demand.cache).lacks(cache),
            })
        });
        let revision = match &workspace {
            Some((_, ws)) if !demands.is_empty() => {
                Some(git::seed::head(&ws.path).await?.to_string())
            }
            _ => None,
        };
        Ok((demands, revision))
    }

    /// Clone the snapshot that suits the worktree of `workspace` best, as for a
    /// new worktree, of each copy cache among `caches` it lacks the outputs of.
    /// Each is taken on its own,
    /// and one that cannot be leaves the command to build it.
    pub async fn take_warmed(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        caches: &[NeededCache],
    ) -> Result<()> {
        let settings = self.workspace_settings(daemon, workspace).await?;
        let repo = self.repository(&workspace.repository.id).await?;
        for NeededCache { name, .. } in caches {
            let Some(cache) = settings.caches.get(name).filter(|cache| cache.is_copy()) else {
                continue;
            };
            if !Destination::of(&repo, workspace, name).lacks(cache) {
                continue;
            }
            let taking = self.take_one(daemon, (&repo, workspace), &settings, name);
            if let Err(error) = taking.await {
                log!("{} takes no warmed {name}: {error:#}", workspace.name);
            }
        }
        Ok(())
    }

    async fn take_one(
        &self,
        daemon: &dyn Daemon,
        (repo, workspace): (&Repository, &Workspace),
        settings: &Effective,
        cache: &str,
    ) -> Result<()> {
        let name = &workspace.name;
        let layout = Layout::of(repo, cache);
        let slot = self.seed_slot(repo, &layout);
        // Resets stage in the same directory.
        let _staging = slot.reset.lock().await;
        let _reading = slot.read_snapshot().await;
        // Another command may have built or taken them meanwhile.
        let activity = Activity::new(None);
        let idle = activity.check(&self.store.state(), workspace, WorkspaceState::Ready);
        if idle.is_err() {
            log!("{name} takes no warmed {cache}: other work uses its worktree");
            return Ok(());
        }
        let plan = self.workspace_plan(daemon, repo, &layout, workspace, settings);
        let Some(plan) = plan.await? else {
            return Ok(());
        };
        let snapshots = self.snapshots(&layout).await?;
        if snapshots.is_empty() {
            return Ok(());
        }
        layout.ensure_owned()?;
        let untracked = git::seed::untracked(&workspace.path).await?;
        let chosen = choose_snapshot(workspace, &plan, snapshots, &untracked).await;
        let Some(Chosen { snapshot, .. }) = chosen else {
            return Ok(());
        };
        let staging = Staging::of(&layout);
        staging.purge().await?;
        let staged = staging.prepare(&snapshot.paths)?;
        let private = staging.private();
        let cloned = snapshot.clone_outputs(&staged, &snapshot.paths, Some(&private));
        cloned.await?;
        let destination = Destination::of(repo, workspace, cache);
        let installing = self.install_taken((repo, workspace), destination, &staging, snapshot);
        let installed = while_updating(daemon, workspace, installing).await;
        let purged = staging.purge().await;
        installed.and(purged)
    }

    /// Install the outputs of `snapshot` that `staging` holds. Lists the
    /// worktree's changes only now, since staging takes long enough for its
    /// owner to save a file.
    async fn install_taken(
        &self,
        (repo, workspace): (&Repository, &Workspace),
        destination: Destination,
        staging: &Staging,
        snapshot: Snapshot,
    ) -> Result<()> {
        let activity = Activity::new(None);
        let idle = activity.check(&self.store.state(), workspace, WorkspaceState::Updating);
        if idle.is_err() {
            log!(
                "{} takes no warmed outputs: other work uses its worktree",
                workspace.name
            );
            return Ok(());
        }
        let began = staging.now()?;
        let Chosen { snapshot, changed } = list_changes(&workspace.path, snapshot).await?;
        let alone = !self.holds_outputs(repo, workspace).await?;
        let staging = staging.clone();
        off_runtime::run(move || {
            let listed = Listed { began, changed };
            let dates = Dates::touch_changed(&snapshot, &destination.worktree, &listed)?;
            destination.install(&staging, &snapshot.paths)?;
            // Files that look older than they are would make other outputs,
            // built before their last change, look current.
            match alone {
                true => dates.restore(),
                false => Ok(()),
            }
        })
        .await
    }

    /// Whether the worktree of `workspace` may hold outputs of any build: files
    /// Git does not track, or a copy cache's private directory in use.
    async fn holds_outputs(&self, repo: &Repository, workspace: &Workspace) -> Result<bool> {
        if git::seed::holds_untracked(&workspace.path).await? {
            return Ok(true);
        }
        let private =
            shoal_core::caches::Layout::of(repo).private(&workspace.repository.worktree.id);
        off_runtime::run(move || match fs::read_dir(private) {
            Ok(caches) => {
                for cache in caches {
                    if !is_empty(&cache?.path()) {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        })
        .await
    }

    /// The snapshots a warming that needs `needed` would start from now, by
    /// cache.
    pub(super) fn needed_builds(
        &self,
        repo: &Repository,
        needed: &[(Layout, Plan)],
    ) -> Attempt<BTreeMap<String, SeedBuild>> {
        let mut builds = BTreeMap::new();
        for (from, needed) in needed {
            let slot = self.seed_slot(repo, from);
            let _reading = slot
                .try_read_snapshot()
                .ok_or(Interrupted::Snapshot(slot))?;
            if let Some(snapshot) = usable_snapshot(from, needed)? {
                builds.insert(needed.cache.clone(), snapshot.build());
            }
        }
        Ok(builds)
    }

    /// Clone the copy caches among `needed` into `layout`'s worktree, checked
    /// out at `tip` and [cleared](clear_outputs) for the warming `plan`
    /// describes. Then restore the tracked files inside them as `tip` has them.
    /// Returns the snapshots it starts from, by cache.
    pub(super) async fn take_needed(
        &self,
        repo: &Repository,
        layout: &Layout,
        (plan, tip): (&Plan, &CommitId),
        needed: &[(Layout, Plan)],
    ) -> Attempt<BTreeMap<String, SeedBuild>> {
        let worktree = layout.worktree();
        let mut builds = BTreeMap::new();
        let mut took: Vec<(Snapshot, HashSet<String>)> = Vec::new();
        for (from, needed) in needed {
            let slot = self.seed_slot(repo, from);
            let _reading = slot
                .try_read_snapshot()
                .ok_or(Interrupted::Snapshot(slot))?;
            let Some(snapshot) = usable_snapshot(from, needed)? else {
                log!("warming {} starts without {}", plan.cache, needed.cache);
                continue;
            };
            builds.insert(needed.cache.clone(), snapshot.build());
            if !needed.is_copy() {
                continue;
            }
            let commit = snapshot.commit.as_str();
            let changed = changed_between(&worktree, commit, tip.as_str()).await?;
            let private = layout.private().join(&needed.cache);
            let cloned = snapshot.clone_outputs(&worktree, &snapshot.paths, Some(&private));
            if !cloned.await?.is_empty() {
                took.push((snapshot, changed));
            }
        }
        if needed.iter().any(|(_, needed)| needed.is_copy()) {
            self.try_seed_checkout(repo, layout, tip).await?;
        }
        if took.is_empty() {
            return Ok(builds);
        }
        off_runtime::run(move || {
            let took: Vec<_> = (took.iter())
                .map(|(snapshot, changed)| (snapshot, changed))
                .collect();
            date_new_worktree(&worktree, &took)
        })
        .await?;
        Ok(builds)
    }
}

/// Delete the outputs that the warming `plan` describes left in `layout`'s
/// worktree, and those of the caches it needs. Tools judge outputs by file
/// times, which fresh clones of the needed caches set.
pub(super) async fn clear_outputs(
    layout: &Layout,
    plan: &Plan,
    needed: &[(Layout, Plan)],
) -> Result<()> {
    let plans = std::iter::once(plan).chain(needed.iter().map(|(_, needed)| needed));
    let outputs: Vec<String> = plans
        .flat_map(|plan| plan.settings.outputs.paths.iter().cloned())
        .collect();
    let (root, private) = (layout.worktree(), layout.private());
    off_runtime::run(move || {
        subvolume::destroy_outputs(&Btrfs, &root, &outputs);
        for path in &outputs {
            ensure_no_symlink(&root, path)?;
            remove_tree(&root.join(path), &[])?;
        }
        remove_tree(&private, &[])
    })
    .await
}

/// The current snapshot of `layout`, where work under `plan` may use it.
fn usable_snapshot(layout: &Layout, plan: &Plan) -> Result<Option<Snapshot>> {
    let Some(snapshot) = Snapshot::open(layout)? else {
        return Ok(None);
    };
    layout.ensure_owned()?;
    let suits = differences(&plan.settings, &snapshot.settings).is_empty();
    Ok(suits.then_some(snapshot))
}

/// Where a workspace keeps the outputs of one copy cache.
struct Destination {
    worktree: std::path::PathBuf,
    private: std::path::PathBuf,
}

impl Destination {
    fn of(repo: &Repository, workspace: &Workspace, cache: &str) -> Self {
        let private =
            shoal_core::caches::Layout::of(repo).private(&workspace.repository.worktree.id);
        Self {
            worktree: workspace.path.clone(),
            private: private.join(cache),
        }
    }

    /// Whether the worktree holds nothing of `cache`. Shoal creates the empty
    /// private directory for every process.
    fn lacks(&self, cache: &Cache) -> bool {
        let missing = |path: &String| self.worktree.join(path).symlink_metadata().is_err();
        cache.paths.iter().all(missing) && is_empty(&self.private)
    }

    /// Move the outputs `staging` holds here, replacing nothing.
    fn install(&self, staging: &Staging, paths: &[String]) -> Result<()> {
        for path in paths {
            ensure_no_symlink(&self.worktree, path)?;
            ensure!(
                self.worktree.join(path).symlink_metadata().is_err(),
                "{path} appeared meanwhile"
            );
        }
        for path in paths {
            let target = self.worktree.join(path);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::rename(staging.output(path), target)?;
        }
        let private = staging.private();
        if private.symlink_metadata().is_ok() {
            if let Some(parent) = self.private.parent() {
                fs::create_dir_all(parent)?;
            }
            // Renaming a directory replaces an empty one and no other.
            fs::rename(private, &self.private)?;
        }
        Ok(())
    }
}

fn is_empty(dir: &Path) -> bool {
    match fs::read_dir(dir) {
        Ok(mut entries) => entries.next().is_none(),
        Err(error) => error.kind() == ErrorKind::NotFound,
    }
}

#[cfg(test)]
mod tests;
