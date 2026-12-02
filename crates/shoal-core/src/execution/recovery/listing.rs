//! Which stopped agents and last sessions a space's files keep, as the store
//! records them, so the daemon lists them without reading the directory.
use crate::paths::StateFiles;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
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
        let (execution, kind, agent) = if let Some(id) = name.strip_suffix(AGENT_SUFFIX) {
            let agent = Record::load(&path).map(|record| record.map(|record| record.agent));
            (id, SavedKind::Stopped, agent)
        } else if let Some(id) = name.strip_suffix(LAST_SESSION_SUFFIX) {
            let agent = LastSession::load(&path).map(|last| last.map(|last| last.agent));
            (id, SavedKind::LastSession, agent)
        } else {
            continue;
        };
        let agent = match agent {
            Ok(None) => continue,
            Ok(Some(agent)) => Some(agent),
            Err(_) => None,
        };
        files.push(SavedFile {
            execution: ExecutionId::from(execution.to_owned()),
            kind,
            agent,
            stopped_at: saved_at(&path),
        });
    }
    files.sort_by(|a, b| {
        let key = |file: &SavedFile| file.kind == SavedKind::LastSession;
        (key(a), &a.execution).cmp(&(key(b), &b.execution))
    });
    Ok(files)
}
