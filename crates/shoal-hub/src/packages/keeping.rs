//! The hub keeps each space's latest package whole before it replaces the
//! one before.
use shoal_store::{State, Write};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context as _, Result, bail, ensure};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::AlertKind,
    hub::{availability::Availability, packages::PackageStart},
};
use tokio::sync::OwnedRwLockReadGuard;

use shoal_core::fsutil::off_runtime;
use shoal_daemon_base::notifications::About;

use super::kept::{self, Change, KeptPackage, KeptState};
use crate::{
    Hub,
    daemon::Daemon,
    directory, log,
    streams::{Answering, Incoming, Outgoing},
    time::UnixTime,
};

const EXTENSION: &str = "shoal";

#[derive(Default)]
pub(crate) struct Kept {
    /// Held while a package's file takes its place or goes, so a sweep never
    /// deletes one whose record is being written.
    files: tokio::sync::Mutex<()>,
    refusal_alerted: AtomicBool,
    #[cfg(test)]
    fixed_free_bytes: std::sync::Mutex<Option<u64>>,
}

impl Kept {
    /// Read `free` bytes as the state directory's free space from now on, so
    /// a test keeps off the free space of the machine running it.
    #[cfg(test)]
    pub(crate) fn fix_free_bytes(&self, free: u64) {
        *self.fixed_free_bytes.lock().unwrap() = Some(free);
    }

    async fn free_bytes(&self, state: &Path) -> Result<u64> {
        #[cfg(test)]
        if let Some(free) = *self.fixed_free_bytes.lock().unwrap() {
            return Ok(free);
        }
        let state = state.to_owned();
        let read = move || shoal_core::fsutil::disk_space::available_bytes(&state);
        Ok(tokio::task::spawn_blocking(read).await??)
    }
}

/// `built_at` is by the
/// machine's clock, and `arrived_at`, when it began to arrive, by the hub's.
pub(crate) struct Sent {
    pub member: MemberId,
    pub space: SpaceId,
    pub built_at: UnixTime,
    pub arrived_at: UnixTime,
    pub continuation: Continuation,
    pub handed_over: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Continuation {
    pub start: Option<PackageStart>,
}

impl Hub {
    pub(crate) async fn keep_package(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        sent: Sent,
        answering: Answering,
    ) -> Result<()> {
        let (out, up) = self.accept_package(daemon, &sent, answering).await?;
        let hub = self.clone();
        tokio::spawn(async move {
            let (kept, operation) = hub.take_package(sent, up).await;
            out.end(kept.err().map(|error| format!("{error:#}"))).await;
            drop(operation);
        });
        Ok(())
    }

    pub(super) async fn accept_package(
        &self,
        daemon: &dyn Daemon,
        sent: &Sent,
        answering: Answering,
    ) -> Result<(Outgoing, Incoming)> {
        self.ensure_package_room(daemon).await?;
        let listed = lists_under(&self.store.state(), &sent.space, &sent.member);
        ensure!(
            listed,
            "the hub lists space {} under another machine or none",
            sent.space
        );
        let (out, up) = answering.streams(true);
        Ok((out, up.context("a package comes up a duplex stream")?))
    }

    /// The caller holds the returned daemon operation until it answered, so an update never exits
    /// between the two. Returns none once the daemon is exiting.
    pub(super) async fn take_package(
        &self,
        sent: Sent,
        up: Incoming,
    ) -> (Result<()>, Option<OwnedRwLockReadGuard<()>>) {
        let space = sent.space.clone();
        let received = self.receive_package(up).await;
        let operation = self.gates.operation_unless_exiting().await;
        let kept = match (received, &operation) {
            (Ok((incoming, size)), Some(_)) => {
                (self.place_package(sent, size, incoming.into_temp_path())).await
            }
            (Ok(_), None) => Err(anyhow::anyhow!(
                "the hub's daemon is restarting; send it again once it is back"
            )),
            (Err(error), _) => Err(error),
        };
        if let Err(error) = &kept {
            log!("hub: could not keep the package of space {space}: {error:#}");
        }
        (kept, operation)
    }

    async fn receive_package(&self, mut up: Incoming) -> Result<(tempfile::NamedTempFile, u64)> {
        let incoming = self.beside_packages(|builder, directory| {
            (builder.tempfile_in(directory))
                .with_context(|| format!("create a file in {}", directory.display()))
        });
        let incoming = incoming.await?;
        let size = up.write_to(incoming.reopen()?).await?;
        Ok((incoming, size))
    }

    pub(super) async fn incoming_package_directory(&self) -> Result<tempfile::TempDir> {
        self.beside_packages(|builder, directory| {
            (builder.tempdir_in(directory))
                .with_context(|| format!("create a directory in {}", directory.display()))
        })
        .await
    }

    async fn beside_packages<T: Send + 'static>(
        &self,
        create: impl FnOnce(&tempfile::Builder<'_, '_>, &Path) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let directory = self.package_directory();
        off_runtime::run(move || {
            std::fs::create_dir_all(&directory)
                .with_context(|| format!("create {}", directory.display()))?;
            create(tempfile::Builder::new().prefix(".incoming-"), &directory)
        })
        .await
    }

    /// A file that cannot take its place leaves the one
    /// before and its record as they were; one that cannot be recorded, as
    /// once its space ended, goes, and its machine sends the space again.
    /// A package its machine built before the one the hub keeps is refused
    /// before it touches that one, as when a regular upload finishes after
    /// the final package of a shutdown.
    pub(super) async fn place_package(
        &self,
        sent: Sent,
        size: u64,
        incoming: tempfile::TempPath,
    ) -> Result<()> {
        let path = self.package_path(&sent.space);
        let _files = self.packages.files.lock().await;
        let Sent {
            member,
            space,
            built_at,
            arrived_at,
            continuation,
            handed_over,
        } = sent;
        let kept = built_at_of(&self.store.state(), &space, &member)?;
        if kept.is_some_and(|kept| kept > built_at) {
            bail!("the hub keeps a newer package of space {space} from this machine");
        }
        (incoming.persist(&path))
            .map_err(|error| error.error)
            .with_context(|| format!("write {}", path.display()))?;
        let recorded = (self.store)
            .write(move |tx| {
                let continued = (&continuation, handed_over);
                record(tx, (&member, &space), (built_at, size), continued)?;
                super::dark::caught_up(tx, &member, &space, arrived_at)
            })
            .await;
        if recorded.is_err() {
            let _ = off_runtime::run(move || Ok(std::fs::remove_file(path)?)).await;
        }
        recorded
    }

    pub(super) async fn ensure_package_room(&self, daemon: &dyn Daemon) -> Result<()> {
        let threshold = (self.config.current().machine.overload.warning).disk_free_bytes();
        let free = self.packages.free_bytes(&self.paths.state).await?;
        let alerted = &self.packages.refusal_alerted;
        if free >= threshold {
            alerted.store(false, Ordering::Relaxed);
            return Ok(());
        }
        let message = format!(
            "The hub keeps no new packages of intermittent machines' spaces while its disk has {:.1} GiB free, below the overload warning threshold of {} GiB; once space is free, the machines send the spaces that changed",
            free as f64 / f64::from(1 << 30),
            threshold >> 30,
        );
        if !alerted.swap(true, Ordering::Relaxed) {
            let about = About::named(None);
            (self.notify(daemon, about, AlertKind::HubPackageRefused, message.clone())).await;
        }
        bail!("{message}")
    }

    /// Packages that came with a hand-over stay, which may continue a space
    /// later.
    pub(crate) async fn forget_packages_out_of_risk(&self, member: &MemberId) {
        let kept = keeps_any(&self.store.state(), member);
        if !kept.unwrap_or(false) {
            return;
        }
        let id = member.clone();
        match self
            .store
            .write(move |tx| forget_out_of_risk(tx, &id))
            .await
        {
            Ok(0) => {}
            Ok(_) => self.delete_ended_packages().await,
            Err(error) => log!("hub: could not forget the packages of machine {member}: {error:#}"),
        }
    }

    pub(crate) async fn packages_lacking_of(&self, member: &MemberId) -> Result<Vec<SpaceId>> {
        let member = member.clone();
        lacking_of(&self.store.state(), &member)
    }

    pub(crate) async fn delete_ended_packages(&self) {
        let directory = self.package_directory();
        let _files = self.packages.files.lock().await;
        let deleted = async {
            let kept = kept_spaces(&self.store.state())?;
            off_runtime::run(move || delete_files_without(&directory, &kept)).await
        };
        if let Err(error) = deleted.await {
            log!("hub: could not delete the packages of ended spaces: {error:#}");
        }
    }

    pub(super) fn package_directory(&self) -> PathBuf {
        self.paths.state.join("hub").join("packages")
    }

    pub(crate) fn package_path(&self, id: &SpaceId) -> PathBuf {
        (self.package_directory()).join(format!("{id}.{EXTENSION}"))
    }
}

fn lists_under(state: &State, id: &SpaceId, member: &MemberId) -> bool {
    directory::owner(state, id).as_ref() == Some(member)
}

fn record(
    tx: &Write<'_>,
    (member, id): (&MemberId, &SpaceId),
    (built_at, size): (UnixTime, u64),
    (continuation, handed_over): (&Continuation, bool),
) -> Result<()> {
    ensure!(
        lists_under(&tx.state(), id, member),
        "space {id} ended on this machine while its package came"
    );
    let start = (continuation.start.as_ref())
        .map(crate::kept_messages::keep)
        .transpose()?;
    let package = KeptPackage {
        member: member.clone(),
        built_at,
        size,
        kept_at: UnixTime::now(),
        start,
    };
    kept::keep(tx, id, package, handed_over)
}

fn lacking_of(state: &State, member: &MemberId) -> Result<Vec<SpaceId>> {
    let kept: HashSet<SpaceId> = (kept::of_member(state, member)?.into_iter())
        .map(|kept| kept.space)
        .collect();
    let listed = directory::listed_under(state, member).into_iter();
    Ok(listed.filter(|id| !kept.contains(id)).collect())
}

pub(crate) fn built_at_of(
    state: &State,
    id: &SpaceId,
    member: &MemberId,
) -> Result<Option<UnixTime>> {
    let kept = kept::of_space(state, id)?.filter(|kept| &kept.package.member == member);
    Ok(kept.map(|kept| kept.package.built_at))
}

fn keeps_any(state: &State, member: &MemberId) -> Result<bool> {
    let mut kept = kept::of_member(state, member)?.into_iter();
    Ok(kept.any(|kept| kept.state == KeptState::Kept))
}

fn forget_out_of_risk(tx: &Write<'_>, member: &MemberId) -> Result<usize> {
    let availability = crate::availability::of_member(&tx.state(), member, UnixTime::now())?;
    let dark = super::dark::dark_at(&tx.state(), member);
    let out_of_risk = out_of_risk(availability.availability, dark);
    kept::change_of(tx, member, Change::NotAtRisk { out_of_risk })
}

fn out_of_risk(availability: Availability, dark: Option<UnixTime>) -> bool {
    availability == Availability::AlwaysOn && dark.is_none()
}

pub(crate) fn revoked(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    kept::change_of(tx, member, Change::Revoked).map(drop)
}

fn kept_spaces(state: &State) -> Result<HashSet<String>> {
    let kept = kept::all(state)?.into_iter();
    Ok(kept.map(|kept| kept.space.to_string()).collect())
}

fn delete_files_without(directory: &Path, kept: &HashSet<String>) -> Result<()> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        let path = entry?.path();
        let space = (path
            .extension()
            .is_some_and(|extension| extension == EXTENSION))
        .then(|| path.file_stem().and_then(|stem| stem.to_str()))
        .flatten();
        if let Some(space) = space
            && !kept.contains(space)
        {
            std::fs::remove_file(&path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
