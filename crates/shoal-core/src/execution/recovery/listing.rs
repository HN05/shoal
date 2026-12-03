//! Which stopped agents and last sessions a space's files keep, as the store
//! records them, so the daemon lists them without reading the directory.
use crate::paths::StateFiles;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_ends::EndCause;
use shoal_states::states;
use std::path::PathBuf;

use anyhow::Result;

use super::{
    AGENT_SUFFIX, LAST_SESSION_SUFFIX, LastSession, LastSessionExt as _, Record, RecordExt as _,
    record_path, saved_at,
};
use crate::{agent::Agent, paths::Paths, time::UnixTime};

states!(
    /// The file that keeps a saved agent.
    SavedKind {
        /// A recovery record, of an agent Shoal stopped with its work
        /// unfinished.
        Stopped => "stopped",
        /// A last session, of an agent that stopped or exited, which a
        /// restore continues.
        LastSession => "last_session",
    }
);

/// A stopped agent or last session that one of a space's files keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedFile {
    pub execution: ExecutionId,
    pub kind: SavedKind,
    /// Its agent, `None` when its file cannot be read.
    pub agent: Option<Agent>,
    /// When it stopped, which is when its file was last saved.
    pub stopped_at: Option<UnixTime>,
    /// Why it stopped: [`EndCause::Unknown`] for a stopped agent whose record
    /// names none, and none for a last session of an agent that exited on
    /// its own or whose file cannot be read.
    pub cause: Option<EndCause>,
}

impl SavedFile {
    /// The file that keeps it in the space `space_id`.
    pub fn path(&self, paths: &Paths, space_id: &SpaceId) -> PathBuf {
        match self.kind {
            SavedKind::Stopped => record_path(paths, space_id, &self.execution),
            SavedKind::LastSession => LastSession::path(paths, space_id, &self.execution),
        }
    }
}

/// The stopped agents and then the last sessions that the space's files
/// keep, each by execution. A file consumed while this reads is left out.
pub fn saved_files(paths: &Paths, space_id: &SpaceId) -> Result<Vec<SavedFile>> {
    let entries = match std::fs::read_dir(paths.space_state(space_id)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let (execution, kind, saved) = if let Some(id) = name.strip_suffix(AGENT_SUFFIX) {
            let saved = Record::load(&path).map(|record| {
                record.map(|record| {
                    (
                        record.agent,
                        Some(record.cause.unwrap_or(EndCause::Unknown)),
                    )
                })
            });
            (id, SavedKind::Stopped, saved)
        } else if let Some(id) = name.strip_suffix(LAST_SESSION_SUFFIX) {
            let saved = LastSession::load(&path)
                .map(|last| last.map(|last| (last.agent, last.stop.and_then(|stop| stop.cause))));
            (id, SavedKind::LastSession, saved)
        } else {
            continue;
        };
        let (agent, cause) = match saved {
            Ok(None) => continue,
            Ok(Some((agent, cause))) => (Some(agent), cause),
            Err(_) => (None, None),
        };
        files.push(SavedFile {
            execution: ExecutionId::from(execution.to_owned()),
            kind,
            agent,
            stopped_at: saved_at(&path),
            cause,
        });
    }
    files.sort_by(|a, b| {
        let key = |file: &SavedFile| file.kind == SavedKind::LastSession;
        (key(a), &a.execution).cmp(&(key(b), &b.execution))
    });
    Ok(files)
}
