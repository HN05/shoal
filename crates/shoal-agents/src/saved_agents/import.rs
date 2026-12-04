//! The import of what earlier releases saved for `shoal resume` as files
//! under each space's state directory: recovery records, restore requests,
//! last sessions, stopped commands and running agents' sessions. Startup
//! imports them into the store and deletes them, so no other code reads
//! them. Wrappers of earlier releases that write them later are not
//! supported.
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use rusqlite::Connection;
use serde::Deserialize;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_store::Write;

use super::rows::{self, Restore};
use super::sessions;
use crate::Agents;
use crate::execution::recovery::{Carried, LastSession, Record, valid_session};
use crate::follow_ups::FollowUps;
use crate::log;
use crate::paths::StateFiles as _;

const RECORD: &str = ".recovery.json";
const REQUEST: &str = ".restore-request.json";
const COMMAND: &str = ".command.json";
const SESSION: &str = ".session";
const LAST_SESSION: &str = ".last-session.json";
const CARRIED: &str = ".carried.json";
const STAGED: &str = ".last-session.json.staged";

/// What one execution saved in a space's files.
#[derive(Default)]
struct Files {
    record: Option<(Record, UnixTime)>,
    request: Option<BTreeMap<String, String>>,
    command: Option<(Vec<String>, UnixTime)>,
    session: Option<AgentSessionId>,
    last_session: Option<(LastSession, UnixTime)>,
    carried: Option<Carried>,
}

/// A stopped command as its file kept it.
#[derive(Deserialize)]
struct CommandFile {
    argv: Vec<String>,
}

impl Agents {
    /// Import what each space's files saved into the store, deleting each
    /// file once its rows commit. The import marks each file it took in the
    /// transaction of its rows, so a file whose deletion fails is deleted
    /// again rather than imported again. A file that cannot be read stays,
    /// logged.
    pub async fn import_saved_files(&self) -> Result<()> {
        let spaces = self.store.read(shoal_store::spaces::all_facts).await?;
        let imported = self.store.read(imported).await?;
        for space in spaces {
            let directory = self.paths.space_state(&space.id);
            let (saved, read) = read_space(&directory, &imported)?;
            if read.is_empty() {
                continue;
            }
            let (id, taken) = (space.id.clone(), read.clone());
            (self.write_saved(move |tx| {
                let mut follow_ups = FollowUps::default();
                for (execution, files) in saved {
                    follow_ups = follow_ups.and(import(tx, (&id, &execution), files)?);
                }
                mark_imported(tx, &taken)?;
                Ok(((), follow_ups))
            }))
            .await
            .with_context(|| format!("import what space {} saved", space.id))?;
            self.remove_imported(read).await;
        }
        Ok(())
    }

    /// Delete the imported files `read`, then forget the marks of those gone.
    async fn remove_imported(&self, read: Vec<PathBuf>) {
        let removed: Vec<PathBuf> = (read.into_iter())
            .filter(|path| match std::fs::remove_file(path) {
                Ok(()) => true,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
                Err(error) => {
                    log!("imported {} not removed: {error:#}", path.display());
                    false
                }
            })
            .collect();
        let forgotten = (self.store).write(move |tx| forget_imported(tx, &removed));
        if let Err(error) = forgotten.await {
            log!("marks of deleted imported files not forgotten: {error:#}");
        }
    }
}

/// The files an import took whose deletion has not been seen.
fn imported(db: &Connection) -> Result<HashSet<String>> {
    let mut statement = db.prepare("SELECT path FROM saved_file_imports")?;
    let paths = statement.query_map([], |row| row.get(0))?;
    Ok(paths.collect::<rusqlite::Result<_>>()?)
}

fn mark_imported(tx: &Write<'_>, paths: &[PathBuf]) -> Result<()> {
    let mut insert =
        tx.prepare_cached("INSERT OR IGNORE INTO saved_file_imports(path) VALUES (?1)")?;
    for path in paths {
        insert.execute([mark(path)])?;
    }
    Ok(())
}

fn forget_imported(tx: &Write<'_>, paths: &[PathBuf]) -> Result<()> {
    let mut delete = tx.prepare_cached("DELETE FROM saved_file_imports WHERE path=?1")?;
    for path in paths {
        delete.execute([mark(path)])?;
    }
    Ok(())
}

/// The mark that names the file at `path`.
fn mark(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Write what `files` keep of `execution` in `space` as rows. Sessions
/// come first, so the record of an agent that kept none takes the one its
/// execution carried.
fn import(
    tx: &shoal_store::Write<'_>,
    (space, execution): (&SpaceId, &ExecutionId),
    files: Files,
) -> Result<FollowUps> {
    let key = (space, execution);
    if let Some(carried) = files.carried {
        sessions::carry(tx, key, carried)?;
    }
    if let Some(session) = &files.session {
        sessions::report(tx, key, session)?;
    }
    let mut follow_ups = FollowUps::default();
    if let Some((last, at)) = files.last_session {
        follow_ups = follow_ups.and(rows::save_last_session(tx, space, last, at)?);
    }
    if let Some((record, at)) = files.record {
        let restore = match (files.request, record.waiting.clone()) {
            (Some(environment), _) => Restore::Queue(environment),
            (None, Some(wrapper)) => Restore::Wrapper(wrapper),
            (None, None) => Restore::User,
        };
        follow_ups = follow_ups.and(rows::save_agent(tx, key, record, Some(restore), at)?);
    }
    if let Some((argv, at)) = files.command {
        follow_ups = follow_ups.and(rows::save_command(tx, key, argv, at)?);
    }
    Ok(follow_ups)
}

/// What the files in `directory` saved, by execution, with each file read.
/// A file an earlier import took, as `imported` marks it, is only listed
/// as read, for its deletion.
fn read_space(
    directory: &Path,
    imported: &HashSet<String>,
) -> Result<(BTreeMap<ExecutionId, Files>, Vec<PathBuf>)> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Default::default());
        }
        Err(error) => return Err(error.into()),
    };
    let mut saved: BTreeMap<ExecutionId, Files> = BTreeMap::new();
    let mut read = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.ends_with(STAGED) || imported.contains(&mark(&path)) {
            read.push(path);
            continue;
        }
        let Some((execution, suffix)) = split(name) else {
            continue;
        };
        let files = saved.entry(execution.clone()).or_default();
        match read_file(&path, &execution, suffix, files) {
            Ok(()) => read.push(path),
            Err(error) => log!("saved file {} not imported: {error:#}", path.display()),
        }
    }
    Ok((saved, read))
}

/// The execution a saved file's `name` names, with its suffix.
fn split(name: &str) -> Option<(ExecutionId, &'static str)> {
    [RECORD, REQUEST, COMMAND, SESSION, LAST_SESSION, CARRIED]
        .into_iter()
        .find_map(|suffix| {
            Some((
                ExecutionId::from(name.strip_suffix(suffix)?.to_owned()),
                suffix,
            ))
        })
}

/// Read the file at `path`, which `execution` saved with `suffix`, into
/// `files`.
fn read_file(path: &Path, execution: &ExecutionId, suffix: &str, files: &mut Files) -> Result<()> {
    let bytes = std::fs::read(path)?;
    let at = modified(path);
    match suffix {
        RECORD => files.record = Some((serde_json::from_slice(&bytes)?, at)),
        REQUEST => files.request = Some(serde_json::from_slice(&bytes)?),
        COMMAND => {
            let command: CommandFile = serde_json::from_slice(&bytes)?;
            files.command = Some((command.argv, at));
        }
        SESSION => {
            let session = String::from_utf8(bytes)?;
            files.session = valid_session(&session).then(|| AgentSessionId::from(session));
        }
        LAST_SESSION => {
            let last: LastSession = serde_json::from_slice(&bytes)?;
            let last = LastSession {
                execution: execution.clone(),
                ..last
            };
            files.last_session = Some((last, at));
        }
        _ => files.carried = Some(serde_json::from_slice(&bytes)?),
    }
    Ok(())
}

/// When the file at `path` was last saved, which is when what it keeps
/// stopped.
fn modified(path: &Path) -> UnixTime {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .map(UnixTime::from_system_time)
        .unwrap_or_else(|_| UnixTime::now())
}

#[cfg(test)]
mod tests;
