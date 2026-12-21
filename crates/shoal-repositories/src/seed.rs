use shoal_git::seed::TrackedFiles;
use shoal_ids::repository_ids::RepositoryId;
use shoal_refs::CommitId;
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use shoal_core::{
    fsutil::{
        copy::clone_tree,
        off_runtime,
        subvolume::{self, Btrfs, Subvolumes},
    },
    shoal_dirs::{Contents, ShoalDir, remove_file},
};

pub mod build;
pub mod builds;
mod container;
mod displaced;
mod image;
mod kept;
pub mod reset;
mod starts;
pub mod state;
mod steps;
pub mod waits;
mod worktree;

pub use worktree::is_seed_worktree;

use build::{Settings, Toolchains};

/// The snapshot's manifest. A manifest of an earlier shape has another name,
/// so its snapshot counts as none and the next refresh rebuilds the seed.
const MANIFEST: &str = "snapshot.v3.json";
const OUTPUTS: &str = "outputs";
const SPARE: &str = "spare";
const SPARE_STAGING: &str = "spare.new";
const SPARE_TAKEN: &str = "spare.taken";

#[derive(Debug, Clone)]
pub struct Layout {
    dir: ShoalDir,
}

impl Layout {
    pub fn new(workspaces_dir: &Path, repository_id: &RepositoryId) -> Self {
        Self {
            dir: ShoalDir::new(workspaces_dir, repository_id, Contents::Seed),
        }
    }

    pub fn of(repo: &shoal_protocol::model::Repository) -> Self {
        Self {
            dir: ShoalDir::of(repo, Contents::Seed),
        }
    }

    pub fn is_worktree(&self, path: &Path) -> bool {
        let worktree = self.worktree();
        path == worktree || fs::canonicalize(&worktree).is_ok_and(|real| real == path)
    }

    pub fn root(&self) -> &Path {
        self.dir.root()
    }

    pub fn worktree(&self) -> PathBuf {
        self.root().join("worktree")
    }

    pub fn claim(&self) -> Result<()> {
        self.dir.create()
    }

    /// Shoal never builds in or deletes from a seed directory it did not create.
    pub fn ensure_owned(&self) -> Result<()> {
        self.dir.ensure_own()
    }

    pub fn worktree_owner(&self) -> String {
        format!("seed:{}", self.dir.owner())
    }

    pub fn lock_reason(&self) -> String {
        format!("Shoal seed of repository {}", self.dir.owner())
    }

    pub fn remove_owned(&self) -> Result<()> {
        if self.root().symlink_metadata().is_err() {
            return Ok(());
        }
        self.ensure_owned()?;
        for directory in [self.snapshot(), self.staging(), self.retired()] {
            remove_snapshot_dir(&directory, &[])?;
        }
        self.remove_kept()?;
        for directory in [self.converted(), self.subvolume_probe()] {
            remove_tree(&directory, &[])?;
        }
        remove_file(&self.log())?;
        remove_file(&self.container_marker())?;
        remove_file(&self.container_git_config())?;
        self.dir.unmark()
    }

    /// The `DOCKER_HOST` of the API a build in an image started a step's
    /// container on, until a removal confirms the container gone.
    pub(super) fn container_marker(&self) -> PathBuf {
        self.root().join("container")
    }

    pub(super) fn container_git_config(&self) -> PathBuf {
        self.root().join("container.gitconfig")
    }

    pub fn log(&self) -> PathBuf {
        self.root().join("build.log")
    }

    fn snapshot(&self) -> PathBuf {
        self.root().join("snapshot")
    }

    fn staging(&self) -> PathBuf {
        self.root().join("snapshot.new")
    }

    fn retired(&self) -> PathBuf {
        self.root().join("snapshot.old")
    }

    fn converted(&self) -> PathBuf {
        self.root().join("converted")
    }

    fn subvolume_probe(&self) -> PathBuf {
        self.root().join("subvolume.probe")
    }

    fn empty_staging(&self, paths: &[String]) -> Result<PathBuf> {
        self.ensure_owned()?;
        let staging = self.staging();
        remove_snapshot_dir(&staging, paths)?;
        self.remove_retired()?;
        fs::create_dir_all(staging.join(OUTPUTS))?;
        Ok(staging)
    }

    pub fn remove_retired(&self) -> Result<()> {
        remove_snapshot_dir(&self.retired(), &[])?;
        self.remove_retired_kept()?;
        remove_tree(&self.converted(), &[])
    }

    /// Destroys the recorded subvolumes so removing the worktree need not
    /// delete their files one by one.
    pub fn destroy_worktree_outputs(&self) {
        let outputs = recorded_outputs(&self.snapshot());
        subvolume::destroy_outputs(&Btrfs, &self.worktree(), &outputs);
    }

    fn spare(&self) -> PathBuf {
        self.snapshot().join(SPARE)
    }

    pub fn has_spare(&self) -> bool {
        self.spare().symlink_metadata().is_ok()
    }

    fn spare_staging(&self) -> PathBuf {
        self.snapshot().join(SPARE_STAGING)
    }

    /// Where a new worktree moves the spare before taking its outputs, so a
    /// refill can replace it meanwhile.
    fn spare_taken(&self) -> PathBuf {
        self.snapshot().join(SPARE_TAKEN)
    }
}

/// What a frozen snapshot holds: the commit it was built from, the outputs it
/// cloned, the modification time of every tracked file the build saw
/// unmodified and of the directories holding them, and the tracked files the
/// build saw modified.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub commit: CommitId,
    pub settings: Settings,
    pub toolchains: Toolchains,
    paths: Vec<String>,
    times: Vec<(String, u64, u32)>,
    modified: Vec<String>,
    #[serde(skip)]
    dir: PathBuf,
}

impl Snapshot {
    pub fn open(layout: &Layout) -> Result<Option<Self>> {
        Self::read(&layout.snapshot())
    }

    fn read(dir: &Path) -> Result<Option<Self>> {
        let path = dir.join(MANIFEST);
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(|snapshot| {
                    Some(Self {
                        dir: dir.to_owned(),
                        ..snapshot
                    })
                })
                .with_context(|| format!("read {}", path.display())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("read {}", path.display())),
        }
    }

    /// The current snapshot stays in use meanwhile. On a filesystem with
    /// subvolumes, each output becomes one, so this and later freezes take
    /// snapshots of it. Callers exclude other stages and installs.
    pub async fn stage(layout: &Layout, paths: &[String]) -> Result<Staged> {
        Self::stage_with(&clone_tree, &Btrfs, layout, paths).await
    }

    async fn stage_with(
        copy: &impl AsyncFn(&Path, &Path) -> Result<()>,
        volumes: &impl Subvolumes,
        layout: &Layout,
        paths: &[String],
    ) -> Result<Staged> {
        let staging = {
            let (layout, paths) = (layout.clone(), paths.to_vec());
            off_runtime::run(move || layout.empty_staging(&paths)).await?
        };
        let worktree = layout.worktree();
        let mut conversion = Conversion {
            volumes,
            layout,
            usable: None,
        };
        let mut staged = Vec::new();
        for path in paths {
            let source = worktree.join(path);
            if source.symlink_metadata().is_err() {
                continue;
            }
            let destination = staging.join(OUTPUTS).join(path);
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)?;
            }
            let aside = conversion.aside(&source, path);
            stage_output(copy, volumes, &source, &destination, aside.as_deref()).await?;
            staged.push(path.clone());
        }
        Ok(Staged { paths: staged })
    }

    /// Only the current snapshot has spares.
    pub fn is_current(&self, layout: &Layout) -> bool {
        self.dir == layout.snapshot()
    }

    /// Leaves any path that already exists there.
    pub async fn clone_outputs(&self, worktree: &Path, paths: &[String]) -> Result<Vec<String>> {
        self.clone_outputs_with(&clone_tree, worktree, paths).await
    }

    async fn clone_outputs_with(
        &self,
        copy: &impl AsyncFn(&Path, &Path) -> Result<()>,
        worktree: &Path,
        paths: &[String],
    ) -> Result<Vec<String>> {
        let outputs = self.dir.join(OUTPUTS);
        let mut cloned = Vec::new();
        for path in self.paths.iter().filter(|path| paths.contains(path)) {
            let destination = worktree.join(path);
            if destination.symlink_metadata().is_ok() {
                continue;
            }
            if let Err(error) = ensure_no_symlink(worktree, path) {
                for path in &cloned {
                    remove_tree(&worktree.join(path), &[])?;
                }
                return Err(error);
            }
            let result = match destination.parent() {
                Some(parent) => fs::create_dir_all(parent).map_err(anyhow::Error::from),
                None => Ok(()),
            };
            let result = match result {
                Ok(()) => copy(&outputs.join(path), &destination).await,
                Err(error) => Err(error),
            };
            if let Err(error) = result {
                // A worktree starts with the whole seed or none of it. A
                // clone that failed partway, as on a full disk, leaves part
                // of its tree, whose build records name files it lacks.
                for path in cloned.iter().chain([path]) {
                    remove_tree(&worktree.join(path), &[])?;
                }
                return Err(error);
            }
            cloned.push(path.clone());
        }
        Ok(cloned)
    }

    /// A new worktree takes the spare instead of cloning the outputs itself.
    /// Returns whether it cloned. Callers exclude other refills and changes to
    /// the snapshot, but not clones or takers.
    pub async fn refill_spare(&self, layout: &Layout) -> Result<bool> {
        self.refill_spare_with(&clone_tree, layout).await
    }

    async fn refill_spare_with(
        &self,
        copy: &impl AsyncFn(&Path, &Path) -> Result<()>,
        layout: &Layout,
    ) -> Result<bool> {
        layout.ensure_owned()?;
        if layout.has_spare() {
            return Ok(false);
        }
        let staging = layout.spare_staging();
        remove_tree(&staging, &self.paths)?;
        let outputs = layout.snapshot().join(OUTPUTS);
        if let Err(error) = clone_spare(copy, &outputs, &staging, &self.paths).await {
            remove_tree(&staging, &self.paths)?;
            return Err(error);
        }
        fs::rename(&staging, layout.spare())
            .with_context(|| format!("rename {}", staging.display()))?;
        Ok(true)
    }

    /// `None` leaves the worktree to clone them: no spare is ready, the worktree
    /// already has one of the outputs, or a move failed, as onto another
    /// filesystem, which puts the spare back. Callers exclude other takers.
    pub fn take_spare(
        &self,
        layout: &Layout,
        worktree: &Path,
        paths: &[String],
    ) -> Result<Option<Vec<String>>> {
        let fits = (self.paths.iter())
            .all(|path| paths.contains(path) && worktree.join(path).symlink_metadata().is_err());
        if !fits {
            return Ok(None);
        }
        let Some(taken) = claim_spare(layout, &self.paths)? else {
            return Ok(None);
        };
        let mut moved = Vec::new();
        for path in &self.paths {
            // The clone that follows meets the same problem and reports it.
            if move_output(&taken, worktree, path).is_err() {
                return_outputs(worktree, &taken, &moved)?;
                return put_back(layout, &taken, &self.paths).map(|()| None);
            }
            moved.push(path.clone());
        }
        // What is left are the outputs' empty parent directories.
        remove_tree(&taken, &[])?;
        Ok(Some(moved))
    }

    /// Give a new worktree's [stale](Self::stale) paths the current time and
    /// the rest the seed's.
    pub fn date_new_worktree(&self, worktree: &Path, changed: &HashSet<String>) -> Result<()> {
        self.touch_changes(worktree, changed)?;
        self.restore_times(worktree, changed)
    }

    /// The paths whose content may differ from what the outputs were built
    /// from: those `changed` since the snapshot's commit, those the build
    /// saw modified, and the directories holding either.
    fn stale<'a>(&'a self, changed: &'a HashSet<String>) -> BTreeSet<&'a str> {
        let paths = changed.iter().chain(&self.modified);
        with_directories(paths.map(String::as_str))
    }

    fn touch_changes(&self, root: &Path, changed: &HashSet<String>) -> Result<()> {
        let now = SystemTime::now();
        for path in self.stale(changed) {
            if self
                .settings
                .paths
                .iter()
                .any(|out| Path::new(path).starts_with(out))
                || ensure_no_symlink(root, path).is_err()
            {
                continue;
            }
            let full = root.join(path);
            match full.symlink_metadata() {
                Ok(meta) if meta.is_file() || meta.is_dir() => {
                    fs::File::open(full)?.set_modified(now)?
                }
                Err(error) if error.kind() != ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Cargo's `rerun-if-changed` on a directory reads its time too.
    fn restore_times(&self, worktree: &Path, changed: &HashSet<String>) -> Result<()> {
        let stale = self.stale(changed);
        for (entry, seconds, nanos) in &self.times {
            if stale.contains(entry.as_str()) || ensure_no_symlink(worktree, entry).is_err() {
                continue;
            }
            let path = worktree.join(entry);
            match path.symlink_metadata() {
                Ok(metadata) if metadata.is_file() || metadata.is_dir() => {}
                _ => continue,
            }
            let time = UNIX_EPOCH + Duration::new(*seconds, *nanos);
            // The owner may set times through a read-only handle, so
            // read-only tracked files and directories work too.
            fs::File::open(&path)
                .and_then(|file| file.set_modified(time))
                .with_context(|| format!("set modification time of {}", path.display()))?;
        }
        Ok(())
    }
}

pub struct Staged {
    paths: Vec<String>,
}

impl Staged {
    /// The older snapshots among `keep` stay, and the others, with the replaced
    /// snapshot's spare, wait for [`Layout::remove_retired`]. Callers exclude
    /// readers.
    pub fn install(
        self,
        layout: &Layout,
        (commit, settings, toolchains): (String, Settings, Toolchains),
        files: TrackedFiles,
        keep: &[PathBuf],
    ) -> Result<()> {
        layout.ensure_owned()?;
        let staging = layout.staging();
        let snapshot = Snapshot {
            commit: commit.into(),
            settings,
            toolchains,
            paths: self.paths,
            times: modification_times(&layout.worktree(), files.unmodified)?,
            modified: files.modified,
            dir: layout.snapshot(),
        };
        fs::write(staging.join(MANIFEST), serde_json::to_vec(&snapshot)?)?;
        layout.shelve(keep)?;
        fs::rename(&staging, layout.snapshot())?;
        Ok(())
    }
}

/// Which of the seed worktree's outputs a freeze turns into subvolumes:
/// plain directories, where the probe, run once the first needs it, shows
/// that Shoal can remove the subvolumes it makes.
struct Conversion<'a, V> {
    volumes: &'a V,
    layout: &'a Layout,
    usable: Option<bool>,
}

impl<V: Subvolumes> Conversion<'_, V> {
    /// `None` when it stays as it is. An output reached through a symbolic link
    /// stays, so nothing outside the worktree moves.
    fn aside(&mut self, source: &Path, path: &str) -> Option<PathBuf> {
        let plain = source
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_dir())
            && !self.volumes.is_root(source)
            && ensure_no_symlink(&self.layout.worktree(), path).is_ok();
        let usable = plain
            && *self.usable.get_or_insert_with(|| {
                subvolume::removable_at(self.volumes, &self.layout.subvolume_probe())
            });
        usable.then(|| self.layout.converted().join(path))
    }
}

/// Given `aside`, the plain directory `source` becomes a subvolume first,
/// its tree moved there; when that fails, it stays as it was.
async fn stage_output(
    copy: &impl AsyncFn(&Path, &Path) -> Result<()>,
    volumes: &impl Subvolumes,
    source: &Path,
    destination: &Path,
    aside: Option<&Path>,
) -> Result<()> {
    if let Some(aside) = aside {
        if convert_output(copy, volumes, source, destination, aside)
            .await
            .is_ok()
        {
            return Ok(());
        }
        remove_tree(destination, &[])?;
    }
    copy(source, destination).await
}

/// Make `destination` a subvolume holding a clone of the plain directory
/// `source`, then replace `source` with a writable snapshot of it, moving
/// the plain directory to `aside`. A failed snapshot moves it back.
async fn convert_output(
    copy: &impl AsyncFn(&Path, &Path) -> Result<()>,
    volumes: &impl Subvolumes,
    source: &Path,
    destination: &Path,
    aside: &Path,
) -> Result<()> {
    volumes.create(destination)?;
    copy(source, destination).await?;
    if let Some(parent) = aside.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(source, aside)?;
    if let Err(error) = volumes.snapshot(destination, source) {
        fs::rename(aside, source)?;
        return Err(error.into());
    }
    Ok(())
}

async fn clone_spare(
    copy: &impl AsyncFn(&Path, &Path) -> Result<()>,
    outputs: &Path,
    staging: &Path,
    paths: &[String],
) -> Result<()> {
    fs::create_dir_all(staging)?;
    for path in paths {
        let destination = staging.join(path);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        copy(&outputs.join(path), &destination).await?;
    }
    Ok(())
}

/// A spare an earlier taker left, of the outputs among `paths`, goes first.
fn claim_spare(layout: &Layout, paths: &[String]) -> Result<Option<PathBuf>> {
    let taken = layout.spare_taken();
    remove_tree(&taken, paths)?;
    match fs::rename(layout.spare(), &taken) {
        Ok(()) => Ok(Some(taken)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("rename {}", layout.spare().display())),
    }
}

fn return_outputs(worktree: &Path, taken: &Path, moved: &[String]) -> Result<()> {
    for path in moved {
        // The rename back cannot cross filesystems, as it came.
        fs::rename(worktree.join(path), taken.join(path))
            .with_context(|| format!("return {path} to the spare"))?;
    }
    Ok(())
}

fn move_output(taken: &Path, worktree: &Path, path: &str) -> Result<()> {
    ensure_no_symlink(worktree, path)?;
    let destination = worktree.join(path);
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(taken.join(path), &destination)
        .with_context(|| format!("move {}", destination.display()))
}

/// Deletes it when a refill has made another meanwhile.
fn put_back(layout: &Layout, taken: &Path, paths: &[String]) -> Result<()> {
    match fs::rename(taken, layout.spare()) {
        Ok(()) => Ok(()),
        Err(_) => remove_tree(taken, paths),
    }
}

fn modification_times(worktree: &Path, files: Vec<String>) -> Result<Vec<(String, u64, u32)>> {
    let entries = with_directories(files.iter().map(String::as_str));
    let mut times = Vec::new();
    for entry in entries {
        let Ok(metadata) = worktree.join(entry).symlink_metadata() else {
            continue;
        };
        if !metadata.is_file() && !metadata.is_dir() {
            continue;
        }
        let since = metadata
            .modified()?
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default();
        times.push((entry.to_owned(), since.as_secs(), since.subsec_nanos()));
    }
    Ok(times)
}

fn with_directories<'a>(paths: impl Iterator<Item = &'a str>) -> BTreeSet<&'a str> {
    let mut entries = BTreeSet::new();
    for path in paths {
        entries.insert(path);
        entries.extend(path.match_indices('/').map(|(end, _)| &path[..end]));
    }
    entries
}

/// A symlink could lead the clone, or its rollback, outside the worktree.
fn ensure_no_symlink(worktree: &Path, path: &str) -> Result<()> {
    let mut current = worktree.to_path_buf();
    for component in Path::new(path)
        .parent()
        .into_iter()
        .flat_map(Path::components)
    {
        current.push(component);
        match current.symlink_metadata() {
            Ok(metadata) => anyhow::ensure!(
                !metadata.file_type().is_symlink(),
                "seed output {path} passes through the symlink {}",
                current.display()
            ),
            Err(_) => break,
        }
    }
    Ok(())
}

/// Destroys first the subvolumes its outputs and spares hold of the outputs
/// among `paths` and those its manifest records.
fn remove_snapshot_dir(dir: &Path, paths: &[String]) -> Result<()> {
    let mut recorded = recorded_outputs(dir);
    recorded.extend_from_slice(paths);
    let outputs: Vec<String> = [OUTPUTS, SPARE, SPARE_STAGING, SPARE_TAKEN]
        .iter()
        .flat_map(|holder| recorded.iter().map(move |path| format!("{holder}/{path}")))
        .collect();
    remove_tree(dir, &outputs)
}

fn recorded_outputs(dir: &Path) -> Vec<String> {
    match Snapshot::read(dir) {
        Ok(Some(snapshot)) => snapshot.paths,
        _ => Vec::new(),
    }
}

/// Destroys first the subvolumes at `outputs` below it and `path` itself
/// when it is one.
fn remove_tree(path: &Path, outputs: &[String]) -> Result<()> {
    subvolume::remove_tree(&Btrfs, path, outputs)
        .with_context(|| format!("remove {}", path.display()))
}

#[cfg(test)]
mod tests;
