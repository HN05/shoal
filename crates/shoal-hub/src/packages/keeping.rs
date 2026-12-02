//! The hub's side of packages: keeping each space's latest one, whole,
//! before it replaces the one before.
use rusqlite::Connection;
use shoal_store::Write;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context as _, Result, bail, ensure};
use rusqlite::{OptionalExtension as _, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_schedule::placement::snapshot::Request;
use shoal_store::records::Json;
use tokio::sync::OwnedRwLockReadGuard;

use shoal_core::fsutil::off_runtime;
use shoal_daemon_base::notifications::About;
use shoal_protocol::{alerts::AlertKind, hub::availability::Availability};

use crate::{
    Hub,
    daemon::Daemon,
    directory, log,
    streams::{Incoming, Outgoing, Streams},
    time::UnixTime,
};

/// The extension of a kept package's file, named by its space's ID.
const EXTENSION: &str = "shoal";

/// What the hub keeps of its packages while it runs.
#[derive(Default)]
pub(crate) struct Kept {
    /// Held while a package's file takes its place or goes, so a sweep never
    /// deletes one whose record is being written.
    files: tokio::sync::Mutex<()>,
    /// Whether the user heard that the hub refuses packages for its disk,
    /// which they hear again once it took one meanwhile.
    refusal_alerted: AtomicBool,
}

/// A package `member` sends of `space`, with what continues the space from
/// it elsewhere, and whether it came with a hand-over. `built_at` is by the
/// machine's clock, and `arrived_at`, when it began to arrive, by the hub's.
pub(crate) struct Sent {
    pub member: MemberId,
    pub space: SpaceId,
    pub built_at: UnixTime,
    pub arrived_at: UnixTime,
    pub continuation: Continuation,
    pub handed_over: bool,
}

shoal_store::stored_record! {
    /// What the hub keeps of a package beside its space, its machine, the
    /// start that continues it and whether a hand-over sent it.
    pub(crate) PackageRecord(StoredPackage) in hub_packages.record;
    schema = crate::SCHEMA;
    samples = vec![
        StoredPackage {
            built_at: UnixTime::from_seconds(1_700_000_000),
            size: 4096,
            kept_at: UnixTime::from_seconds(1_700_000_060),
            within: None,
        },
        StoredPackage {
            built_at: UnixTime::from_seconds(1_700_000_000),
            size: 4096,
            kept_at: UnixTime::from_seconds(1_700_000_060),
            within: Some(SpaceId::from("space-0".to_owned())),
        },
    ];
}

/// What the hub keeps of a package in its record.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredPackage {
    pub built_at: UnixTime,
    /// Its size in bytes.
    pub size: u64,
    pub kept_at: UnixTime,
    /// The workspace whose worktree the space, a chat, runs in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<SpaceId>,
}

/// What continues a space from its package elsewhere: the start its agent
/// would make, which places it, and for a chat in a workspace's worktree,
/// that workspace, which it follows.
#[derive(Debug, Clone, Default)]
pub(crate) struct Continuation {
    pub start: Option<Request>,
    pub within: Option<SpaceId>,
}

impl Hub {
    /// Take the package `sent` that its machine writes up the duplex stream
    /// `stream` of `streams`, ending this side of it once the package is
    /// kept whole, or with why not; refused at once while the hub's disk is
    /// low or the directory lists the space under another machine or none.
    pub(crate) async fn keep_package(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        sent: Sent,
        streams: (&Streams, u64),
    ) -> Result<()> {
        let (out, up) = self.accept_package(daemon, &sent, streams).await?;
        let hub = self.clone();
        tokio::spawn(async move {
            let (kept, operation) = hub.take_package(sent, up).await;
            out.end(kept.err().map(|error| format!("{error:#}"))).await;
            drop(operation);
        });
        Ok(())
    }

    /// This side of the duplex stream `stream` of `streams` that the
    /// package `sent` comes up, and what comes up it; refused at once
    /// while the hub's disk is low or the directory lists the space under
    /// another machine or none.
    pub(super) async fn accept_package(
        &self,
        daemon: &dyn Daemon,
        sent: &Sent,
        (streams, stream): (&Streams, u64),
    ) -> Result<(Outgoing, Incoming)> {
        self.ensure_package_room(daemon).await?;
        let (member, space) = (sent.member.clone(), sent.space.clone());
        let listed = (self.store).read(move |tx| lists_under(tx, &space, &member));
        ensure!(
            listed.await?,
            "the hub lists space {} under another machine or none",
            sent.space
        );
        let (out, up) = streams.answering(stream, true);
        Ok((out, up.context("a package comes up a duplex stream")?))
    }

    /// Read the package `sent` from `up` to its end, keep it, and return how
    /// that went. It returns the daemon operation it kept the package in too,
    /// which the caller holds until it answered, so an update never exits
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

    /// The package its machine writes up `up`, read to its end into a new
    /// file beside the kept ones, with its size.
    async fn receive_package(&self, mut up: Incoming) -> Result<(tempfile::NamedTempFile, u64)> {
        let incoming = self.beside_packages(|builder, directory| {
            (builder.tempfile_in(directory))
                .with_context(|| format!("create a file in {}", directory.display()))
        });
        let incoming = incoming.await?;
        let size = up.write_to(incoming.reopen()?).await?;
        Ok((incoming, size))
    }

    /// A new directory beside the kept packages, for a package this machine
    /// writes itself to take shape in before it takes its place.
    pub(super) async fn incoming_package_directory(&self) -> Result<tempfile::TempDir> {
        self.beside_packages(|builder, directory| {
            (builder.tempdir_in(directory))
                .with_context(|| format!("create a directory in {}", directory.display()))
        })
        .await
    }

    /// What `create` makes, with an incoming entry's name, in the directory
    /// of the kept packages, which it creates first.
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

    /// Move `incoming`, which holds the package `sent` of `size` bytes, to
    /// its place, then record it while the directory still lists its space
    /// under its machine. A file that cannot take its place leaves the one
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
        let (id, from) = (space.clone(), member.clone());
        let kept = self
            .store
            .read(move |tx| built_at_of(tx, &id, &from))
            .await?;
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

    /// Refuse a package while the disk of the hub's state directory has less
    /// free space than the overload warning threshold. The user hears of it the
    /// first time since the hub last took a package.
    pub(super) async fn ensure_package_room(&self, daemon: &dyn Daemon) -> Result<()> {
        let threshold = (self.config.current().machine.overload.warning).disk_free_bytes();
        let state = self.paths.state.clone();
        let free = tokio::task::spawn_blocking(move || {
            shoal_core::fsutil::disk_space::available_bytes(&state)
        })
        .await??;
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

    /// Forget the packages of `member` once it reported that it is not at
    /// risk, when it is an `always_on` machine that is not dark: such a
    /// machine keeps packages on the hub only while it is at risk. Those
    /// that came with a hand-over stay, which may continue a space later.
    pub(crate) async fn forget_packages_out_of_risk(&self, member: &MemberId) {
        let id = member.clone();
        let kept = self.store.read(move |tx| keeps_any(tx, &id)).await;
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

    /// As the hub: the spaces it lists under `member` whose packages it
    /// keeps none of. A space another machine took over is that machine's.
    pub(crate) async fn packages_lacking_of(&self, member: &MemberId) -> Result<Vec<SpaceId>> {
        let member = member.clone();
        self.store.read(move |tx| lacking_of(tx, &member)).await
    }

    /// Delete the files of the packages whose records went, as with their
    /// spaces.
    pub(crate) async fn delete_ended_packages(&self) {
        let directory = self.package_directory();
        let _files = self.packages.files.lock().await;
        let deleted = async {
            let kept = self.store.read(kept_spaces).await?;
            off_runtime::run(move || delete_files_without(&directory, &kept)).await
        };
        if let Err(error) = deleted.await {
            log!("hub: could not delete the packages of ended spaces: {error:#}");
        }
    }

    /// Where the hub keeps packages.
    pub(super) fn package_directory(&self) -> PathBuf {
        self.paths.state.join("hub").join("packages")
    }

    pub(crate) fn package_path(&self, id: &SpaceId) -> PathBuf {
        (self.package_directory()).join(format!("{id}.{EXTENSION}"))
    }
}

/// Whether the directory lists the space `id` under `member`.
fn lists_under(tx: &Connection, id: &SpaceId, member: &MemberId) -> Result<bool> {
    Ok(directory::owner(tx, id)?.as_ref() == Some(member))
}

/// Record `member`'s package of the space `id`, built at `built_at`, of
/// `size` bytes, in place of the one before. It records what continues the
/// space from it too, and whether it came with a hand-over, while the
/// directory lists the space under `member`. A package of a space a
/// hand-over sent stays one, since the hub may still continue the space
/// from it.
fn record(
    tx: &Write<'_>,
    (member, id): (&MemberId, &SpaceId),
    (built_at, size): (UnixTime, u64),
    (continuation, handed_over): (&Continuation, bool),
) -> Result<()> {
    ensure!(
        lists_under(tx, id, member)?,
        "space {id} ended on this machine while its package came"
    );
    let start = (continuation.start.as_ref())
        .map(crate::kept_messages::column)
        .transpose()?;
    let stored = StoredPackage {
        built_at,
        size,
        kept_at: UnixTime::now(),
        within: continuation.within.clone(),
    };
    write_package(tx, (member, id), (start, handed_over), stored)
}

/// Keep `member`'s package of the space `id`, with the start that continues
/// it, whether a hand-over sent it and `stored`. A package of the same
/// machine stays handed over once one was.
fn write_package(
    tx: &Write<'_>,
    (member, id): (&MemberId, &SpaceId),
    (start, handed_over): (Option<Json<crate::kept_messages::KeptMessage>>, bool),
    stored: StoredPackage,
) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_packages(space_id, member_id, start, handed_over, record)
         VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT(space_id) DO UPDATE SET member_id=excluded.member_id,
            start=excluded.start, record=excluded.record,
            handed_over=excluded.handed_over
                OR (hub_packages.handed_over AND hub_packages.member_id=excluded.member_id)",
        params![
            id,
            member,
            start,
            handed_over,
            Json::<PackageRecord>::new(stored),
        ],
    )?;
    Ok(())
}

fn lacking_of(tx: &Connection, member: &MemberId) -> Result<Vec<SpaceId>> {
    let mut statement = tx.prepare(
        "SELECT space_id FROM hub_spaces WHERE member_id=?1
         AND space_id NOT IN (SELECT space_id FROM hub_packages WHERE member_id=?1)",
    )?;
    let ids = statement.query_map([member], |row| row.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

/// When `member` built the package the hub keeps of the space `id`, none
/// while it keeps none of `member`'s.
pub(crate) fn built_at_of(
    tx: &Connection,
    id: &SpaceId,
    member: &MemberId,
) -> Result<Option<UnixTime>> {
    let stored: Option<Json<PackageRecord>> = tx
        .query_row(
            "SELECT record FROM hub_packages WHERE space_id=?1 AND member_id=?2",
            params![id, member],
            |row| row.get(0),
        )
        .optional()?;
    Ok(stored.map(|stored| stored.into_inner().built_at))
}

/// Whether the hub keeps any package `member` sent but with a hand-over.
fn keeps_any(tx: &Connection, member: &MemberId) -> Result<bool> {
    let kept = "SELECT EXISTS(SELECT 1 FROM hub_packages WHERE member_id=?1 AND NOT handed_over)";
    Ok(tx.query_row(kept, [member], |row| row.get(0))?)
}

/// Forget every package `member` sent but with a hand-over, when it is an
/// `always_on` machine that is not dark, returning how many it forgot.
fn forget_out_of_risk(tx: &Write<'_>, member: &MemberId) -> Result<usize> {
    let availability = crate::availability::of_member(tx, member, UnixTime::now())?;
    let dark = super::dark::dark_at(tx, member)?;
    if !out_of_risk(availability.availability, dark) {
        return Ok(0);
    }
    forget_sent(tx, member)
}

/// Whether a machine of `availability`, dark since `dark` if at all, is out
/// of risk, so the hub keeps none of its packages.
fn out_of_risk(availability: Availability, dark: Option<UnixTime>) -> bool {
    availability == Availability::AlwaysOn && dark.is_none()
}

/// Forget every package `member` sent but with a hand-over, returning how
/// many it forgot.
fn forget_sent(tx: &Write<'_>, member: &MemberId) -> Result<usize> {
    Ok(tx.execute(
        "DELETE FROM hub_packages WHERE member_id=?1 AND NOT handed_over",
        [member],
    )?)
}

/// Forget `member`'s package of the space `id`, which the directory no
/// longer lists under it.
pub(crate) fn forget_unlisted(tx: &Write<'_>, id: &SpaceId, member: &MemberId) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_packages WHERE space_id=?1 AND member_id=?2",
        params![id, member],
    )?;
    Ok(())
}

/// Forget every package `member` sent, as once the hub revoked it.
pub(crate) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    tx.execute("DELETE FROM hub_packages WHERE member_id=?1", [member])?;
    Ok(())
}

fn kept_spaces(tx: &Connection) -> Result<HashSet<String>> {
    let mut statement = tx.prepare("SELECT space_id FROM hub_packages")?;
    let ids = statement.query_map([], |row| row.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

/// Delete the package files in `directory` whose spaces are not among
/// `kept`, leaving those still arriving.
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
