//! A space is gone when no space has its ID; its `removed_space_files` record
//! says how long its files stay.
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::FileEventKind;
use shoal_store::space_files::{
    RemovedFiles, RemovedFilesWriter, SpaceFileRow, SpaceFileWriter, StoredSpaceFile,
};
use shoal_store::{Key, State, Write};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::model::RemovedSpace;
use crate::spaces::export::records::taken;

use super::{
    AttachedFile, AttachedTo, Attacher, FileSource, HomeKey, KeptCopy, Space, layout::Copy,
};
use shoal_protocol::files::SentFile;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::transfer::PackagedFile;

fn attached(state: &State, file: &SpaceFileRow) -> AttachedFile {
    let StoredSpaceFile {
        space,
        source,
        name,
        title,
        bytes,
        created_at,
    } = file.record.clone();
    let expires_at = shoal_store::space_files::removed_files(state, &file.space_id)
        .map(|removed| removed.expires_at);
    AttachedFile {
        id: file.id,
        space: AttachedTo {
            id: file.space_id.clone(),
            name: space,
        },
        source,
        name,
        title,
        copy: KeptCopy::Here {
            path: file.path.clone(),
        },
        bytes,
        created_at,
        attached_by: file.attached_by.clone().into(),
        expires_at,
        session: file.session.clone().map(Into::into),
    }
}

fn space(file: &SpaceFileRow) -> Space {
    Space {
        id: file.space_id.clone(),
        name: file.record.space.to_string(),
        repository_id: file.repository_id.clone(),
        root_dir: file.root_dir.clone(),
    }
}

pub fn record(
    tx: &Write<'_>,
    space_id: &SpaceId,
    source: FileSource,
    attacher: &Attacher,
    copies: &[Copy],
) -> Result<()> {
    let Some(home) = home(&tx.state(), space_id) else {
        return Ok(());
    };
    taken::ensure_files_stay(&tx.state(), space_id)?;
    let attached = Attached {
        space_id,
        home: &home,
        source,
        attacher,
        created_at: crate::time::UnixTime::now(),
    };
    for copy in copies {
        let recorded = shoal_store::space_files::file_at(&tx.state(), &copy.path).cloned();
        match recorded {
            Some(recorded) => retitle(tx, recorded, copy.title.as_deref()),
            None => insert(tx, &attached, copy)?,
        }
    }
    Ok(())
}

struct Attached<'a> {
    space_id: &'a SpaceId,
    home: &'a Home,
    source: FileSource,
    attacher: &'a Attacher,
    created_at: crate::time::UnixTime,
}

fn insert(tx: &Write<'_>, attached: &Attached<'_>, copy: &Copy) -> Result<()> {
    let name = file_name(&copy.path);
    let writer = SpaceFileWriter::new();
    let file = SpaceFileRow {
        id: shoal_store::kind_ids::next(tx, &writer),
        space_id: attached.space_id.clone(),
        parent_id: attached.home.parent_id.clone(),
        repository_id: attached.home.repository_id.clone(),
        root_dir: attached.home.root_dir.clone(),
        path: copy.path.clone(),
        attached_by: attached.attacher.clone().into(),
        session: copy.session.clone().map(Into::into),
        record: StoredSpaceFile {
            space: attached.home.name.clone(),
            source: attached.source,
            name,
            title: copy.title.clone(),
            bytes: copy.bytes,
            created_at: attached.created_at,
        },
    };
    add(tx, file)
}

fn add(tx: &Write<'_>, file: SpaceFileRow) -> Result<()> {
    shoal_store::journal::file_event(tx, FileEventKind::Added, &file)?;
    tx.put(&SpaceFileWriter::new(), file);
    Ok(())
}

/// A file a package carried here, with its copy at `path`.
#[derive(Debug, Clone)]
pub struct Arrival {
    pub file: PackagedFile,
    pub path: PathBuf,
}

pub(super) fn arrive(
    tx: &Write<'_>,
    removed: &RemovedSpace,
    files: Vec<Arrival>,
) -> Result<BTreeMap<i64, i64>> {
    let mut arrived = BTreeMap::new();
    for Arrival { file, path } in files {
        let there = file.id;
        let kept = shoal_store::space_files::file_at(&tx.state(), &path).map(|kept| kept.id);
        let id = kept.unwrap_or_else(|| shoal_store::kind_ids::next(tx, &SpaceFileWriter::new()));
        let row = arrived_row(id, removed, file, path);
        match kept {
            Some(_) => tx.put(&SpaceFileWriter::new(), row),
            None => add(tx, row)?,
        }
        arrived.insert(there, id);
    }
    if !arrived.is_empty() {
        keep_until(tx, &removed.space_id, removed.expires_at);
    }
    Ok(arrived)
}

fn arrived_row(id: i64, removed: &RemovedSpace, file: PackagedFile, path: PathBuf) -> SpaceFileRow {
    SpaceFileRow {
        id,
        space_id: removed.space_id.clone(),
        parent_id: removed.parent.id.clone(),
        repository_id: removed.repository_id.clone(),
        root_dir: removed.root_dir.as_ref().map(PathBuf::from),
        attached_by: file.attached_by.into(),
        session: file.session.map(Into::into),
        record: StoredSpaceFile {
            space: removed.name.clone(),
            source: file.source,
            name: file_name(&path),
            title: file.title,
            bytes: file.bytes,
            created_at: file.created_at,
        },
        path,
    }
}

/// Keeps those of a removed space at least that long.
fn keep_until(tx: &Write<'_>, space_id: &SpaceId, until: crate::time::UnixTime) {
    let kept = shoal_store::space_files::removed_files(&tx.state(), space_id)
        .map_or(until, |removed| removed.expires_at.max(until));
    let removed = RemovedFiles {
        space_id: space_id.clone(),
        expires_at: kept,
    };
    tx.put(&RemovedFilesWriter::new(), removed);
}

fn file_name(path: &Path) -> String {
    (path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

struct Home {
    name: SpaceName,
    parent_id: SpaceId,
    repository_id: Option<RepositoryId>,
    root_dir: Option<PathBuf>,
}

fn home(state: &State, id: &SpaceId) -> Option<Home> {
    let space = shoal_store::spaces::space(state, id)?;
    Some(Home {
        name: space.record.name.clone(),
        parent_id: shoal_store::parent_records::link(state, id)?
            .parent_id
            .clone(),
        repository_id: space.repository_id.clone(),
        root_dir: space.root_dir.clone(),
    })
}

fn retitle(tx: &Write<'_>, mut file: SpaceFileRow, title: Option<&str>) {
    let Some(title) = title else {
        return;
    };
    file.record.title = Some(title.to_owned());
    tx.put(&SpaceFileWriter::new(), file);
}

fn change_each(tx: &Write<'_>, files: Vec<SpaceFileRow>, change: impl Fn(&mut SpaceFileRow)) {
    for mut file in files {
        change(&mut file);
        tx.put(&SpaceFileWriter::new(), file);
    }
}

fn owned(tx: &Write<'_>, id: &SpaceId) -> Vec<SpaceFileRow> {
    let state = tx.state();
    (shoal_store::space_files::files_of(&state, id).into_iter())
        .cloned()
        .collect()
}

fn rename(tx: &Write<'_>, id: &SpaceId, name: &SpaceName) {
    let files: Vec<SpaceFileRow> = (owned(tx, id).into_iter())
        .filter(|file| file.record.space != *name)
        .collect();
    change_each(tx, files, |file| file.record.space = name.clone());
}

fn space_name(state: &State, id: &SpaceId) -> Option<SpaceName> {
    shoal_store::space_records::name_of(state, id)
}

pub(crate) fn outside_homes(state: &State) -> Vec<(SpaceId, SpaceName, Option<PathBuf>)> {
    let mut homes: Vec<_> = (shoal_store::space_files::files(state).into_iter())
        .filter(|file| file.repository_id.is_none())
        .map(space)
        .map(|space| (space.id, space.name.into(), space.root_dir))
        .collect();
    homes.sort();
    homes.dedup();
    homes
}

pub(super) fn record_all(
    tx: &Write<'_>,
    space_id: &SpaceId,
    source: FileSource,
    attacher: &Attacher,
    copies: &[Copy],
) -> Result<Vec<AttachedFile>> {
    record(tx, space_id, source, attacher, copies)?;
    let state = tx.state();
    (copies.iter())
        .map(|copy| {
            let file = shoal_store::space_files::file_at(&state, &copy.path)
                .with_context(|| format!("no space {space_id} to attach its files to"))?;
            Ok(attached(&state, file))
        })
        .collect()
}

pub(super) fn sent(state: &State, files: &[SentFile]) -> Vec<AttachedFile> {
    (files.iter())
        .filter_map(|sent| {
            let file = shoal_store::space_files::file(state, sent.id)?;
            (file.space_id == sent.space).then(|| attached(state, file))
        })
        .collect()
}

pub(super) fn list(state: &State, space_id: &SpaceId) -> Vec<AttachedFile> {
    (shoal_store::space_files::files_of(state, space_id).into_iter())
        .map(|file| attached(state, file))
        .collect()
}

pub fn count(state: &State, space_id: &SpaceId) -> usize {
    shoal_store::space_files::files_of(state, space_id).len()
}

fn in_home<'a>(state: &'a State, home: &HomeKey) -> impl Iterator<Item = &'a SpaceFileRow> {
    let (repository, root_dir) = (home.repository_id(), home.root_dir().map(PathBuf::from));
    (shoal_store::space_files::files(state).into_iter()).filter(move |file| {
        file.repository_id == repository && (repository.is_some() || file.root_dir == root_dir)
    })
}

pub(super) fn idle(state: &State, home: &HomeKey) -> Vec<AttachedFile> {
    let running = crate::executions::spaces_with_executions(state);
    (in_home(state, home))
        .filter(|file| !shoal_store::spaces::lacks_worktree(state, &file.space_id))
        .filter(|file| !running.contains(&file.space_id))
        .filter(|file| !taken::moving(state, &file.space_id))
        .map(|file| attached(state, file))
        .collect()
}

pub fn roots(state: &State) -> Vec<String> {
    let mut roots: Vec<String> = (shoal_store::space_files::files(state).into_iter())
        .filter(|file| file.repository_id.is_none())
        .filter_map(|file| file.root_dir.as_ref())
        .map(|root| root.to_string_lossy().into_owned())
        .collect();
    roots.sort();
    roots.dedup();
    roots
}

pub(super) fn gone_space(state: &State, id: &SpaceId) -> Option<(Space, SpaceId)> {
    if shoal_store::spaces::exists(state, id) {
        return None;
    }
    let files = shoal_store::space_files::files_of(state, id);
    files
        .last()
        .map(|file| (space(file), file.parent_id.clone()))
}

pub(super) fn kept(state: &State) -> Vec<Space> {
    let present = present(state);
    let mut seen = HashSet::new();
    (shoal_store::space_files::files(state).into_iter())
        .filter(|file| !present.contains(&file.space_id))
        .filter(|file| seen.insert(file.space_id.clone()))
        .map(space)
        .collect()
}

pub fn kept_ids(state: &State) -> Vec<SpaceId> {
    let mut ids: Vec<SpaceId> = kept(state).into_iter().map(|space| space.id).collect();
    ids.sort();
    ids
}

/// The record stays until the files are deleted, so a failed deletion still
/// lists them as the space's.
pub(super) fn expired(state: &State, home: &HomeKey) -> Vec<SpaceId> {
    let present = present(state);
    let now = crate::time::UnixTime::now();
    let mut ids: Vec<SpaceId> = (in_home(state, home))
        .map(|file| file.space_id.clone())
        .filter(|id| !present.contains(id))
        .filter(|id| {
            shoal_store::space_files::removed_files(state, id)
                .is_none_or(|removed| removed.expires_at <= now)
        })
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

fn present(state: &State) -> HashSet<SpaceId> {
    shoal_store::spaces::ids(state).into_iter().collect()
}

pub(super) fn any_in(state: &State, directories: &[PathBuf]) -> bool {
    (shoal_store::space_files::files(state).into_iter())
        .any(|file| (directories.iter()).any(|directory| file.path.starts_with(directory)))
}

pub(super) fn forget(tx: &Write<'_>, ids: &[i64]) -> Result<()> {
    for id in ids {
        let file = shoal_store::space_files::file(&tx.state(), *id).cloned();
        if let Some(file) = file {
            remove(tx, &file)?;
        }
    }
    Ok(())
}

fn remove(tx: &Write<'_>, file: &SpaceFileRow) -> Result<()> {
    shoal_store::journal::file_event(tx, FileEventKind::Removed, file)?;
    tx.remove(&SpaceFileWriter::new(), &Key::new(file.id.to_string()));
    Ok(())
}

pub(super) fn forget_space(tx: &Write<'_>, space_id: &SpaceId) -> Result<()> {
    for file in owned(tx, space_id) {
        remove(tx, &file)?;
    }
    tx.remove(&RemovedFilesWriter::new(), &Key::new(space_id.as_str()));
    Ok(())
}

/// Runs in the transaction that deletes the space's record, before the record
/// goes.
pub fn keep_removed(
    tx: &Write<'_>,
    space_id: &SpaceId,
    expires_at: crate::time::UnixTime,
) -> Result<()> {
    if let Some(name) = space_name(&tx.state(), space_id) {
        rename(tx, space_id, &name);
    }
    reparent(tx, space_id)?;
    let state = tx.state();
    let kept = shoal_store::spaces::exists(&state, space_id)
        && !shoal_store::space_files::files_of(&state, space_id).is_empty();
    if kept {
        let removed = RemovedFiles {
            space_id: space_id.clone(),
            expires_at,
        };
        tx.put(&RemovedFilesWriter::new(), removed);
    }
    Ok(())
}

pub(super) fn forget_expired(tx: &Write<'_>) -> Result<()> {
    let state = tx.state();
    let now = crate::time::UnixTime::now();
    let gone: Vec<SpaceId> = (state.all::<shoal_store::space_files::RemovedFilesKind>())
        .filter(|removed| removed.expires_at <= now)
        .filter(|removed| shoal_store::space_files::files_of(&state, &removed.space_id).is_empty())
        .map(|removed| removed.space_id.clone())
        .collect();
    for id in gone {
        tx.remove(&RemovedFilesWriter::new(), &Key::new(id.as_str()));
    }
    Ok(())
}

pub fn restore(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    if let Some(name) = space_name(&tx.state(), id) {
        rename(tx, id, &name);
    }
    let parent = crate::tree::parent_id(&tx.state(), id)?;
    change_each(tx, owned(tx, id), |file| file.parent_id = parent.clone());
    tx.remove(&RemovedFilesWriter::new(), &Key::new(id.as_str()));
    Ok(())
}

pub fn claim(tx: &Write<'_>, space_id: &SpaceId, until: crate::time::UnixTime) -> Result<()> {
    if shoal_store::space_files::removed_files(&tx.state(), space_id).is_some() {
        keep_until(tx, space_id, until);
    }
    Ok(())
}

fn reparent(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    let state = tx.state();
    let parent = crate::tree::parent_id(&state, id)?;
    let below: Vec<SpaceFileRow> = (shoal_store::space_files::files_below(&state, id).into_iter())
        .cloned()
        .collect();
    change_each(tx, below, |file| file.parent_id = parent.clone());
    Ok(())
}

pub(super) fn forget_repository(tx: &Write<'_>, repository_id: &RepositoryId) -> Result<()> {
    let state = tx.state();
    let files: Vec<SpaceFileRow> = (shoal_store::space_files::files(&state).into_iter())
        .filter(|file| file.repository_id.as_ref() == Some(repository_id))
        .cloned()
        .collect();
    for file in &files {
        remove(tx, file)?;
    }
    Ok(())
}

/// Runs in the transaction that moves the repository's directory.
pub fn rebase(
    tx: &Write<'_>,
    repository_id: &RepositoryId,
    source: &Path,
    destination: &Path,
) -> Result<()> {
    let state = tx.state();
    let moved: Vec<SpaceFileRow> = (shoal_store::space_files::files(&state).into_iter())
        .filter(|file| file.repository_id.as_ref() == Some(repository_id))
        .filter(|file| file.path.starts_with(source))
        .cloned()
        .collect();
    change_each(tx, moved, |file| {
        if let Ok(inside) = file.path.strip_prefix(source) {
            file.path = destination.join(inside);
        }
    });
    Ok(())
}

pub(crate) fn rehome(tx: &Write<'_>, id: &SpaceId, root_dir: &Path) {
    let files: Vec<SpaceFileRow> = (owned(tx, id).into_iter())
        .filter(|file| file.repository_id.is_none())
        .collect();
    change_each(tx, files, |file| {
        let inside = (file.root_dir.as_deref()).and_then(|old| file.path.strip_prefix(old).ok());
        if let Some(inside) = inside {
            file.path = root_dir.join(inside);
        }
        file.root_dir = Some(root_dir.to_owned());
    });
}

#[cfg(test)]
mod tests;
