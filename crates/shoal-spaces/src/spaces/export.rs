use crate::Spaces;
use crate::daemon::Daemon;
use crate::transfer::ManifestExt;
use anyhow::{Context, Result, ensure};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::space_ids::SpaceId;
use std::collections::BTreeMap;
use std::fs::File;

use crate::{
    config::Effective,
    model::{RemovedSpace, Repository, Space},
    removal::{InspectionPolicy, RemovalResult, UnsavedWork},
    transfer::{Carrying, ExportedSpace, Manifest, MoveDestination, SessionSource},
    workspace_files::carried as carried_files,
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::time::UnixTime;
use shoal_protocol::transcripts::Environments;

mod bundles;
mod carried;
mod copy;
pub mod kept;
mod moving;
pub use moving::{HELD_FOR_READER, MovePacking};
pub mod records;
mod retiring;
pub(crate) mod staying;
mod worktree;

struct Prepared {
    repos: Vec<Repository>,
    manifest: Manifest,
    settings: Vec<Result<Effective>>,
    kept_sessions: Vec<SessionSource>,
    warnings: Vec<String>,
}

impl Prepared {
    async fn of(
        daemon: &dyn Daemon,
        record: RemovedSpace,
        carried: Vec<RemovedSpace>,
        settings: Vec<Result<Effective>>,
    ) -> Result<Self> {
        let records: Vec<&RemovedSpace> = std::iter::once(&record).chain(&carried).collect();
        let warnings = records.iter().copied().filter_map(no_session).collect();
        let kept_sessions = daemon.spaces().kept_sessions_of(daemon, &records).await;
        let repos = daemon.spaces().repositories_of(daemon, &records).await?;
        let manifest = daemon.spaces().manifest_of(&repos, record, carried).await?;
        Ok(Self {
            repos,
            manifest,
            settings,
            kept_sessions,
            warnings,
        })
    }
}

impl Spaces {
    /// `file` must be new, and the daemon must be able to write there.
    pub async fn export_removed_space(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        file: std::path::PathBuf,
        carrying: &Carrying,
    ) -> Result<ExportedSpace> {
        shoal_daemon_base::writable::ensure_writable(crate::transfer::directory(&file)).await?;
        let prepared = self.prepare_kept_record(daemon, selector, carrying).await?;
        self.write_prepared(daemon, prepared, file).await
    }

    pub async fn export_removed_moving(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        carrying: &Carrying,
    ) -> Result<ExportedSpace> {
        let prepared = self.prepare_kept_record(daemon, selector, carrying).await?;
        let file = self.new_staged_package(&prepared.manifest.space.record.space_id)?;
        self.write_prepared(daemon, prepared, file).await
    }

    fn new_staged_package(&self, id: &SpaceId) -> Result<std::path::PathBuf> {
        let staging = self.paths.move_packages();
        std::fs::create_dir_all(&staging)
            .with_context(|| format!("create {}", staging.display()))?;
        let file = self.staged_package(id);
        // The caller holds the space's move lock, so a move that stopped
        // left this one.
        if let Err(error) = std::fs::remove_file(&file)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(error).with_context(|| format!("remove {}", file.display()));
        }
        Ok(file)
    }

    async fn prepare_kept_record(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        carrying: &Carrying,
    ) -> Result<Prepared> {
        let (removed, carried) = self.record_with_taken(selector, carrying).await?;
        for record in std::iter::once(&removed).chain(&carried) {
            ensure!(
                record.worked_in.is_none(),
                "the worktree {} worked in stayed on this machine for the spaces that hold it, so its record cannot leave; restore it here",
                record.name
            );
            ensure!(
                record.held_worktrees.is_empty(),
                "the record of {} keeps worktrees it held, which a package does not carry yet; restore it here",
                record.name
            );
        }
        let mut settings = Vec::new();
        for record in std::iter::once(&removed).chain(&carried) {
            settings.push(
                daemon
                    .settings()
                    .space_settings_in(record.repository_id.as_ref())
                    .await,
            );
        }
        self.prepare_removed(daemon, removed, carried, settings)
            .await
    }

    pub async fn taken_records(
        &self,
        selector: &SpaceSelector,
        carrying: &Carrying,
    ) -> Result<Vec<RemovedSpace>> {
        Ok(self.record_with_taken(selector, carrying).await?.1)
    }

    async fn record_with_taken(
        &self,
        selector: &SpaceSelector,
        carrying: &Carrying,
    ) -> Result<(RemovedSpace, Vec<RemovedSpace>)> {
        let records = self.removed_spaces().await?;
        let removed = (records.iter())
            .find(|removed| selector.given_id() == Some(&removed.space_id))
            .with_context(|| format!("no space or restorable space {selector}"))?
            .clone();
        let carried = carried::taken_by_removal(&records, &removed.space_id, carrying);
        Ok((removed, carried))
    }

    async fn prepare_removed(
        &self,
        daemon: &dyn Daemon,
        removed: RemovedSpace,
        carried: Vec<RemovedSpace>,
        settings: Vec<Result<Effective>>,
    ) -> Result<Prepared> {
        for record in std::iter::once(&removed).chain(&carried) {
            worktree::ensure_files_kept(record)?;
        }
        Prepared::of(daemon, removed, carried, settings).await
    }

    /// A move to a joined machine keeps them below the spaces they are below,
    /// detached until the removal here ends, when [`Self::attach_behind`] links
    /// them again. One space that joins meanwhile retains the space.
    async fn leave_uncarried(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        carried: &[Space],
        (carrying, destination): (&Carrying, &MoveDestination),
    ) -> Result<()> {
        match (carrying, destination) {
            (Carrying::Subtree, _) => Ok(()),
            (Carrying::Selected(_), MoveDestination::Machine(_)) => {
                self.detach_behind(space, carried).await
            }
            (Carrying::Selected(_), _) => self.leave_behind(daemon, space, carried).await,
        }
    }

    /// A space that joins meanwhile retains it. For a move another machine
    /// imported, `moved` holds each workspace's checkpoint in its package, from
    /// which none may differ once its removal hooks ran.
    async fn remove_packaged(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        carried: &[Space],
        unsaved: UnsavedWork,
        inspection: InspectionPolicy,
        moved: Option<&BTreeMap<SpaceId, CheckpointNumber>>,
    ) -> Result<RemovalResult> {
        let confirmed = |id: &&SpaceId| unsaved.children().is_none_or(|ids| ids.contains(id));
        let carried = carried.iter().map(|space| &space.id);
        let taking: Vec<SpaceId> = carried.filter(confirmed).cloned().collect();
        let selector = SpaceSelector::id(&space.id);
        (self.remove_selected_taking(daemon, &selector, unsaved, inspection, &taking, moved)).await
    }

    async fn repositories_of(
        &self,
        daemon: &dyn Daemon,
        records: &[&RemovedSpace],
    ) -> Result<Vec<Repository>> {
        let mut repos: Vec<Repository> = Vec::new();
        for id in records
            .iter()
            .filter_map(|record| record.repository_id.as_ref())
        {
            if !repos.iter().any(|repo| &repo.id == id) {
                daemon.repositories().record_origin(id).await;
                repos.push(
                    daemon
                        .repositories()
                        .repository(crate::repository::Selector::from(id))
                        .await?,
                );
            }
        }
        Ok(repos)
    }

    async fn kept_sessions_of(
        &self,
        daemon: &dyn Daemon,
        records: &[&RemovedSpace],
    ) -> Vec<SessionSource> {
        let mut kept = Vec::new();
        for record in records {
            kept.extend(self.kept_session_sources(daemon, record).await);
        }
        kept
    }

    /// `file` must be new.
    async fn write_prepared(
        &self,
        daemon: &dyn Daemon,
        prepared: Prepared,
        file: std::path::PathBuf,
    ) -> Result<ExportedSpace> {
        let Prepared {
            repos,
            manifest,
            settings,
            kept_sessions,
            mut warnings,
        } = prepared;
        let (manifest, left_out) = self
            .write_package(daemon, &repos, manifest, settings, kept_sessions, file)
            .await?;
        warnings.extend(left_out);
        Ok(ExportedSpace { manifest, warnings })
    }

    /// `file` must be new.
    async fn write_package(
        &self,
        daemon: &dyn Daemon,
        repos: &[Repository],
        manifest: Manifest,
        settings: Vec<Result<Effective>>,
        kept: Vec<SessionSource>,
        file: std::path::PathBuf,
    ) -> Result<(Manifest, Vec<String>)> {
        let (mut sessions, mut warnings) = self
            .session_sources(daemon, repos, settings, &manifest)
            .await;
        let is_kept = |found: &SessionSource| {
            (kept.iter()).any(|kept| kept.space == found.space && kept.session == found.session)
        };
        sessions.retain(|found| !is_kept(found));
        sessions.extend(kept);
        let mut manifest = manifest;
        let (files, unreadable) = self.carry_attached(&mut manifest).await?;
        warnings.extend(unreadable);
        warnings.extend(self.carry_stored(&mut manifest)?);
        let bundles = bundles::deliver_all(repos, &mut manifest).await?;
        let paths = bundles.iter().map(bundles::Bundle::path).collect();
        let (manifest, left_out) =
            crate::transfer::export(manifest, sessions, files, paths, file).await?;
        warnings.extend(left_out);
        Ok((manifest, warnings))
    }

    /// Opens the files the package takes, in the manifest's order. A copy takes
    /// none, as it takes no threads.
    async fn carry_attached(&self, manifest: &mut Manifest) -> Result<(Vec<File>, Vec<String>)> {
        let (mut opened, mut warnings) = (Vec::new(), Vec::new());
        if manifest.copy.is_some() {
            return Ok((opened, warnings));
        }
        let state = self.store.state();
        for packaged in crate::transfer::packaged_mut(manifest) {
            let rows = carried_files::carried(&state, &packaged.record.space_id);
            let packed = tokio::task::spawn_blocking(move || carried_files::open(rows))
                .await
                .context("read the attached files")?;
            let (files, copies): (Vec<_>, Vec<_>) = packed.files.into_iter().unzip();
            packaged.files = files;
            opened.extend(copies);
            warnings.extend(packed.warnings);
        }
        Ok((opened, warnings))
    }

    /// What the package takes from the store as it is written, once it lists
    /// its files. A copy takes no threads, since it is new work under an ID of
    /// its own. A post arrives without a file the package leaves out, with a
    /// warning.
    fn carry_stored(&self, manifest: &mut Manifest) -> Result<Vec<String>> {
        let state = self.store.state();
        let now = UnixTime::now();
        let copy = manifest.copy.is_some();
        let mut warnings = Vec::new();
        for packaged in crate::transfer::packaged_mut(manifest) {
            let space = &packaged.record.space_id;
            packaged.notice_sequence = self.records.notices().notice_sequence(&state, space);
            let watches = self.records.saved_watches();
            packaged.watches = watches.pack_watches(&state, space, now)?;
            if copy {
                continue;
            }
            let files = packaged.files.iter().map(|file| file.id).collect();
            let packed = crate::threads::carried::pack(&state, space, &files)?;
            packaged.threads = packed.threads;
            let notices = self.records.notices();
            packaged.heard = (packed.parties.into_iter())
                .map(|party| {
                    let heard = notices.heard(&state, &party);
                    (party, heard)
                })
                .collect();
            if packed.posts_losing_files > 0 {
                warnings.push(format!(
                    "{} posts in the threads of {} arrive without attached files the package leaves out",
                    packed.posts_losing_files, packaged.record.name
                ));
            }
        }
        Ok(warnings)
    }

    /// A session left out gets a warning, and starts over on the importing
    /// machine.
    async fn session_sources(
        &self,
        daemon: &dyn Daemon,
        repos: &[Repository],
        settings: Vec<Result<Effective>>,
        manifest: &Manifest,
    ) -> (Vec<SessionSource>, Vec<String>) {
        let (recorded, mut warnings) = self.recorded_environments(daemon, repos).await;
        let mut sources = Vec::new();
        let spaces = manifest
            .packaged()
            .map(|packaged| &packaged.record.space_id);
        for ((space, sessions), settings) in
            spaces.zip(manifest.each_space_sessions()).zip(settings)
        {
            let settings = match settings {
                Ok(settings) => settings,
                Err(error) => {
                    warnings.push(format!(
                        "cannot export the agents' session files: {error:#}"
                    ));
                    continue;
                }
            };
            let environments = self.space_environments(space, &recorded);
            let space = space.clone();
            let found = tokio::task::spawn_blocking(move || {
                crate::transfer::session_sources(&settings, &environments, (&space, &sessions))
            })
            .await;
            match found {
                Ok((found, more)) => {
                    sources.extend(found);
                    warnings.extend(more);
                }
                Err(error) => {
                    warnings.push(format!("cannot export the agents' session files: {error}"))
                }
            }
        }
        (sources, warnings)
    }

    async fn recorded_environments(
        &self,
        daemon: &dyn Daemon,
        repos: &[Repository],
    ) -> (Vec<BTreeMap<String, String>>, Vec<String>) {
        let mut warnings = Vec::new();
        let mut environments = Vec::new();
        for repo in repos {
            match daemon.agents().agent_environments(&repo.id).await {
                Ok(recorded) => environments.extend(recorded),
                Err(error) => warnings.push(format!(
                    "agents' session files are looked up in the default places only: {error:#}"
                )),
            }
        }
        (environments, warnings)
    }

    fn space_environments(
        &self,
        space: &SpaceId,
        recorded: &[BTreeMap<String, String>],
    ) -> Environments {
        Environments::of_space((&self.paths, space), recorded, self.config.inherited())
    }
}

fn no_session(record: &RemovedSpace) -> Option<String> {
    record.saved_no_session().then(|| {
        format!(
            "{} saved no session of its agent, which starts as a new one where it is imported",
            record.name
        )
    })
}

#[cfg(test)]
mod tests;
