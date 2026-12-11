//! The store's records of attached files. A space is gone when no space
//! has its ID; its row in `removed_space_files` says how long its files
//! stay.
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Read, State, Write};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use super::{
    AttachedFile, AttachedTo, Attacher, FileSource, HomeKey, KeptCopy, Space, layout::Copy,
};
use shoal_protocol::files::SentFile;
use shoal_protocol::space_names::SpaceName;
use shoal_store::records::Json;
use shoal_store::space_files::{SpaceFileRecord, StoredSpaceFile};

mod stored;

use stored::{StoredAttacher, StoredSessionCopy};

shoal_store::stored_record! {
    /// Who attached a file, as its row keeps it.
    AttacherRecord(StoredAttacher) in space_files.attached_by;
    samples = tests::attachers();
}

shoal_store::stored_record! {
    /// The session file a handoff's copy copies, as its row keeps it.
    SessionCopyRecord(StoredSessionCopy) in space_files.session;
    samples = tests::session_copies();
}

const COLUMNS: &str = "id,record,path,attached_by,
    (SELECT expires_at FROM removed_space_files r WHERE r.space_id=space_files.space_id)
        AS expires_at,
    space_id,session";

fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AttachedFile> {
    let StoredSpaceFile {
        space,
        source,
        name,
        title,
        bytes,
        created_at,
    } = stored(row)?;
    Ok(AttachedFile {
        id: row.get("id")?,
        space: AttachedTo {
            id: row.get("space_id")?,
            name: space,
        },
        source,
        name,
        title,
        copy: KeptCopy::Here {
            path: PathBuf::from(row.get::<_, String>("path")?),
        },
        bytes,
        created_at,
        attached_by: row
            .get::<_, Json<AttacherRecord>>("attached_by")?
            .into_inner()
            .into(),
        expires_at: row.get("expires_at")?,
        session: (row.get::<_, Option<Json<SessionCopyRecord>>>("session")?)
            .map(|session| session.into_inner().into()),
    })
}

fn stored(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredSpaceFile> {
    Ok(row.get::<_, Json<SpaceFileRecord>>("record")?.into_inner())
}

/// What a query selects to read a file's space with [`space`].
const SPACE_COLUMNS: &str = "space_id,record,repository_id,parent_id,root_dir";

fn space(row: &rusqlite::Row<'_>) -> rusqlite::Result<Space> {
    Ok(Space {
        id: row.get("space_id")?,
        name: stored(row)?.space.to_string(),
        repository_id: row.get("repository_id")?,
        parent_id: row.get::<_, SpaceId>("parent_id")?.unless_root(),
        root_dir: row
            .get::<_, Option<String>>("root_dir")?
            .map(std::path::PathBuf::from),
    })
}

/// Runs in the caller's transaction. A copy already recorded, as when the
/// same files are sent again, keeps its record and takes any new title.
/// Nothing is recorded for a space that is gone.
pub fn record(
    tx: &Write<'_>,
    space_id: &SpaceId,
    source: FileSource,
    attacher: &Attacher,
    copies: &[Copy],
) -> Result<()> {
    let Some(home) = home(&tx.read(), space_id)? else {
        return Ok(());
    };
    let attached = Attached {
        space_id,
        home: &home,
        source,
        attacher: Json::new(attacher.clone().into()),
        created_at: crate::time::UnixTime::now(),
    };
    for copy in copies {
        match by_path(tx, &copy.path.to_string_lossy())? {
            Some((id, recorded)) => retitle(tx, id, recorded, copy.title.as_deref())?,
            None => insert(tx, &attached, copy)?,
        }
    }
    Ok(())
}

/// What the copies one attachment records share.
struct Attached<'a> {
    space_id: &'a SpaceId,
    home: &'a Home,
    source: FileSource,
    attacher: Json<AttacherRecord>,
    created_at: crate::time::UnixTime,
}

fn insert(tx: &Write<'_>, attached: &Attached<'_>, copy: &Copy) -> Result<()> {
    let name = copy
        .path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let record = StoredSpaceFile {
        space: attached.home.name.clone(),
        source: attached.source,
        name,
        title: copy.title.clone(),
        bytes: copy.bytes,
        created_at: attached.created_at,
    };
    let session =
        (copy.session.clone()).map(|session| Json::<SessionCopyRecord>::new(session.into()));
    tx.execute(
        "INSERT INTO space_files
            (space_id,parent_id,repository_id,root_dir,path,attached_by,session,record)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            attached.space_id,
            attached.home.parent_id,
            attached.home.repository_id,
            attached.home.root_dir,
            copy.path.to_string_lossy(),
            attached.attacher,
            session,
            Json::<SpaceFileRecord>::new(record)
        ],
    )?;
    Ok(())
}

/// Where the space `id` keeps the files it attaches, and under what name
/// and parent; none for a space that is gone.
struct Home {
    name: SpaceName,
    parent_id: SpaceId,
    repository_id: Option<RepositoryId>,
    root_dir: Option<String>,
}

fn home(db: &Read<'_>, id: &SpaceId) -> Result<Option<Home>> {
    let parent_id = parent_or_root(db.state(), id);
    Ok(db
        .query_row(
            "SELECT spaces.record,spaces.repository_id,spaces.root_dir
                FROM spaces WHERE spaces.id=?1",
            [id],
            |row| {
                Ok(Home {
                    name: shoal_store::space_records::name(row, "record")?,
                    parent_id,
                    repository_id: row.get("repository_id")?,
                    root_dir: row.get("root_dir")?,
                })
            },
        )
        .optional()?)
}

/// The parent of the space `id`, which a file records: space 0 for a
/// top-level space.
fn parent_or_root(state: &State, id: &SpaceId) -> SpaceId {
    shoal_store::parent_records::parent_id(state, id).unwrap_or_else(SpaceId::root)
}

/// The record of the copy at `path`, by its ID.
fn by_path(db: &Connection, path: &str) -> Result<Option<(i64, StoredSpaceFile)>> {
    Ok(db
        .query_row(
            "SELECT id,record FROM space_files WHERE path=?1",
            [path],
            |row| Ok((row.get("id")?, stored(row)?)),
        )
        .optional()?)
}

/// Give the file `id` the new `title`, when there is one.
fn retitle(
    tx: &Write<'_>,
    id: i64,
    mut recorded: StoredSpaceFile,
    title: Option<&str>,
) -> Result<()> {
    let Some(title) = title else {
        return Ok(());
    };
    recorded.title = Some(title.to_owned());
    rewrite(tx, id, &recorded)
}

fn rewrite(tx: &Write<'_>, id: i64, recorded: &StoredSpaceFile) -> Result<()> {
    tx.execute(
        "UPDATE space_files SET record=?2 WHERE id=?1",
        params![id, Json::<SpaceFileRecord>::new(recorded.clone())],
    )?;
    Ok(())
}

/// Give the files of the space `id` its name `name`.
fn rename(tx: &Write<'_>, id: &SpaceId, name: &SpaceName) -> Result<()> {
    let recorded: Vec<(i64, StoredSpaceFile)> = tx
        .prepare("SELECT id,record FROM space_files WHERE space_id=?1")?
        .query_map([id], |row| Ok((row.get("id")?, stored(row)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (file, mut record) in recorded {
        if record.space != *name {
            record.space = name.clone();
            rewrite(tx, file, &record)?;
        }
    }
    Ok(())
}

/// The name of the space `id`, none for one that is gone.
fn space_name(state: &State, id: &SpaceId) -> Option<SpaceName> {
    shoal_store::space_records::name_of(state, id)
}

/// Each space without a repository whose files are kept, with its name and
/// the directory it ran in, by ID.
pub(crate) fn outside_homes(db: &Connection) -> Result<Vec<(SpaceId, SpaceName, Option<PathBuf>)>> {
    let spaces: Vec<Space> = db
        .prepare(&format!(
            "SELECT {SPACE_COLUMNS} FROM space_files WHERE repository_id IS NULL"
        ))?
        .query_map([], space)?
        .collect::<rusqlite::Result<_>>()?;
    let mut homes: Vec<_> = (spaces.into_iter())
        .map(|space| (space.id, space.name.into(), space.root_dir))
        .collect();
    homes.sort();
    homes.dedup();
    Ok(homes)
}

/// Returns the copies' records in their order.
pub(super) fn record_all(
    tx: &Write<'_>,
    space_id: &SpaceId,
    source: FileSource,
    attacher: &Attacher,
    copies: &[Copy],
) -> Result<Vec<AttachedFile>> {
    record(tx, space_id, source, attacher, copies)?;
    let records = {
        let mut statement =
            tx.prepare(&format!("SELECT {COLUMNS} FROM space_files WHERE path=?1"))?;
        copies
            .iter()
            .map(|copy| Ok(statement.query_row([copy.path.to_string_lossy()], row)?))
            .collect::<Result<Vec<_>>>()?
    };
    Ok(records)
}

/// In their order. A copy whose record is gone drops out.
pub(super) fn at(db: &Connection, paths: &[PathBuf]) -> Result<Vec<AttachedFile>> {
    let mut statement = db.prepare(&format!("SELECT {COLUMNS} FROM space_files WHERE path=?1"))?;
    let mut records = Vec::new();
    for path in paths {
        let found = statement
            .query_row([path.to_string_lossy()], row)
            .optional()?;
        records.extend(found);
    }
    Ok(records)
}

/// In their order. A file whose record is gone drops out.
pub(super) fn sent(db: &Connection, files: &[SentFile]) -> Result<Vec<AttachedFile>> {
    let mut statement = db.prepare(&format!(
        "SELECT {COLUMNS} FROM space_files WHERE id=?1 AND space_id=?2"
    ))?;
    let mut records = Vec::new();
    for file in files {
        let found = statement
            .query_row(params![file.id, file.space], row)
            .optional()?;
        records.extend(found);
    }
    Ok(records)
}

/// Oldest first.
pub(super) fn list(db: &Connection, space_id: &SpaceId) -> Result<Vec<AttachedFile>> {
    Ok(db
        .prepare(&format!(
            "SELECT {COLUMNS} FROM space_files WHERE space_id=?1 ORDER BY id"
        ))?
        .query_map([space_id], row)?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn count(db: &Connection, space_id: &SpaceId) -> Result<usize> {
    let count: i64 = db.query_row(
        "SELECT COUNT(*) FROM space_files WHERE space_id=?1",
        [space_id],
        |row| row.get(0),
    )?;
    Ok(usize::try_from(count)?)
}

/// Files whose workspace has no recorded execution, running or unresolved,
/// and that no running chat owns. Oldest first.
pub(super) fn idle(db: &Read<'_>, home: &HomeKey) -> Result<Vec<AttachedFile>> {
    let running = crate::executions::spaces_with_executions(db.state());
    let files: Vec<AttachedFile> = db
        .prepare(&format!(
            "SELECT {COLUMNS} FROM space_files WHERE {IN_HOME} ORDER BY id"
        ))?
        .query_map(params![home.repository_id(), home.root_dir()], row)?
        .collect::<rusqlite::Result<_>>()?;
    let mut chats = HashSet::new();
    for file in &files {
        let space = &file.space.id;
        if !chats.contains(space) && shoal_store::spaces::is_chat(db.state(), space) {
            chats.insert(space.clone());
        }
    }
    Ok(files
        .into_iter()
        .filter(|file| !chats.contains(&file.space.id) && !running.contains(&file.space.id))
        .collect())
}

/// A record is in the home of the repository `?1`, or without one in the
/// `root_dir` `?2`.
const IN_HOME: &str = "repository_id IS ?1 AND (?1 IS NOT NULL OR root_dir IS ?2)";

pub fn roots(db: &Connection) -> Result<Vec<String>> {
    Ok(db
        .prepare(
            "SELECT DISTINCT root_dir FROM space_files
                WHERE repository_id IS NULL AND root_dir IS NOT NULL ORDER BY root_dir",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) fn gone_space(db: &Read<'_>, id: &SpaceId) -> Result<Option<Space>> {
    if shoal_store::spaces::exists(db.state(), id) {
        return Ok(None);
    }
    Ok(db
        .query_row(
            &format!(
                "SELECT {SPACE_COLUMNS} FROM space_files WHERE space_id=?1
                    ORDER BY id DESC LIMIT 1"
            ),
            [id],
            space,
        )
        .optional()?)
}

/// Those that attached them first come first.
pub(super) fn kept(db: &Read<'_>) -> Result<Vec<Space>> {
    let present = present(db.state());
    let spaces: Vec<Space> = db
        .prepare(&format!(
            "SELECT {SPACE_COLUMNS} FROM space_files GROUP BY space_id ORDER BY MIN(id)"
        ))?
        .query_map([], space)?
        .collect::<rusqlite::Result<_>>()?;
    Ok((spaces.into_iter())
        .filter(|space| !present.contains(&space.id))
        .collect())
}

pub fn kept_ids(db: &Read<'_>) -> Result<Vec<SpaceId>> {
    let present = present(db.state());
    let ids: Vec<SpaceId> = db
        .prepare("SELECT DISTINCT space_id FROM space_files ORDER BY space_id")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ids.into_iter().filter(|id| !present.contains(id)).collect())
}

/// Includes spaces that never had an expiry. The record stays until the
/// files are deleted, so a failed deletion still lists them as the
/// space's.
pub(super) fn expired(db: &Read<'_>, home: &HomeKey) -> Result<Vec<SpaceId>> {
    let present = present(db.state());
    let ids: Vec<SpaceId> = db
        .prepare(&format!(
            "SELECT DISTINCT space_id FROM space_files WHERE {IN_HOME}
                AND space_id NOT IN (SELECT space_id FROM removed_space_files
                    WHERE expires_at > unixepoch())"
        ))?
        .query_map(params![home.repository_id(), home.root_dir()], |row| {
            row.get(0)
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ids.into_iter().filter(|id| !present.contains(id)).collect())
}

/// The spaces this machine has, whose files no removal keeps.
fn present(state: &State) -> HashSet<SpaceId> {
    shoal_store::spaces::ids(state).into_iter().collect()
}

pub(super) fn any_in(db: &Connection, directories: &[PathBuf]) -> Result<bool> {
    for directory in directories {
        let prefix = format!("{}/", directory.to_string_lossy());
        if crate::store::exists(
            db,
            "SELECT 1 FROM space_files WHERE substr(path,1,length(?1))=?1",
            [&prefix],
        )? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn forget(tx: &Write<'_>, ids: &[i64]) -> Result<()> {
    for id in ids {
        tx.execute("DELETE FROM space_files WHERE id=?1", [id])?;
    }
    Ok(())
}

pub(super) fn forget_space(tx: &Write<'_>, space_id: &SpaceId) -> Result<()> {
    tx.execute("DELETE FROM space_files WHERE space_id=?1", [space_id])?;
    tx.execute(
        "DELETE FROM removed_space_files WHERE space_id=?1",
        [space_id],
    )?;
    Ok(())
}

/// The files keep the space's last name. Moves those it was the parent of to
/// its own parent. Runs in the transaction that deletes the space's record,
/// before the record goes.
pub fn keep_removed(
    tx: &Write<'_>,
    space_id: &SpaceId,
    expires_at: crate::time::UnixTime,
) -> Result<()> {
    if let Some(name) = space_name(&tx.state(), space_id) {
        rename(tx, space_id, &name)?;
    }
    reparent(tx, space_id)?;
    if shoal_store::spaces::exists(&tx.state(), space_id) {
        tx.execute(
            "INSERT OR REPLACE INTO removed_space_files(space_id,expires_at)
                SELECT ?1,?2 WHERE EXISTS(SELECT 1 FROM space_files WHERE space_id=?1)",
            params![space_id, expires_at],
        )?;
    }
    Ok(())
}

/// As when `files rm` deleted them all.
pub(super) fn forget_expired(db: &Write<'_>) -> Result<()> {
    db.execute(
        "DELETE FROM removed_space_files WHERE expires_at <= unixepoch()
            AND space_id NOT IN (SELECT space_id FROM space_files)",
        [],
    )?;
    Ok(())
}

/// Under the space's name and parent now, in the transaction that records
/// the restore.
pub fn restore(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    if let Some(name) = space_name(&tx.state(), id) {
        rename(tx, id, &name)?;
    }
    tx.execute(
        "UPDATE space_files SET parent_id=?2 WHERE space_id=?1",
        params![id, parent_or_root(&tx.state(), id)],
    )?;
    tx.execute("DELETE FROM removed_space_files WHERE space_id=?1", [id])?;
    Ok(())
}

/// Keeps them at least until `until`, while a restore of the space runs.
pub fn claim(tx: &Write<'_>, space_id: &SpaceId, until: crate::time::UnixTime) -> Result<()> {
    tx.execute(
        "UPDATE removed_space_files SET expires_at=?2 WHERE space_id=?1 AND expires_at < ?2",
        params![space_id, until],
    )?;
    Ok(())
}

fn reparent(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    tx.execute(
        "UPDATE space_files SET parent_id=?2 WHERE parent_id=?1",
        params![id, parent_or_root(&tx.state(), id)],
    )?;
    Ok(())
}

pub(super) fn forget_repository(db: &Write<'_>, repository_id: &RepositoryId) -> Result<()> {
    db.execute(
        "DELETE FROM space_files WHERE repository_id=?1",
        [repository_id],
    )?;
    Ok(())
}

/// Runs in the transaction that moves the repository's directory.
pub fn rebase(
    tx: &Write<'_>,
    repository_id: &RepositoryId,
    source: &Path,
    destination: &Path,
) -> Result<()> {
    let recorded: Vec<(i64, String)> = tx
        .prepare("SELECT id,path FROM space_files WHERE repository_id=?1")?
        .query_map([repository_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, path) in recorded {
        if let Ok(inside) = Path::new(&path).strip_prefix(source) {
            tx.execute(
                "UPDATE space_files SET path=?2 WHERE id=?1",
                params![id, destination.join(inside).to_string_lossy()],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
