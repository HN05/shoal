//! What a space saved for `shoal resume`: its stopped agents, last sessions and
//! interrupted commands.
use crate::paths::StateFiles;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use std::{ffi::OsString, path::PathBuf};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

use super::{
    COMMAND_SUFFIX, LastSession, LastSessionExt as _, Record, RecordExt as _, Saved, SavedCommand,
    SavedFile, SavedKind, SavedSession, saved_files,
};
use crate::{
    fsutil::atomic::{Permissions, ReplaceOptions},
    paths::Paths,
    process::identity,
};

/// A command `shoal stop` interrupted, reported by `shoal resume` instead of
/// being rerun: replaying an arbitrary command is not known to be safe.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct CommandRecord {
    pub(crate) argv: Vec<String>,
}

pub fn save_command(
    paths: &Paths,
    space_id: &SpaceId,
    id: &ExecutionId,
    argv: &[OsString],
) -> Result<PathBuf> {
    // A lossy record would report a different command than the one stopped.
    let record = CommandRecord {
        argv: argv
            .iter()
            .map(|arg| arg.to_str().map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or_else(|| anyhow::anyhow!("an argument is not valid UTF-8"))?,
    };
    let directory = paths.space_state(space_id);
    std::fs::create_dir_all(&directory)?;
    let path = directory.join(format!("{id}{COMMAND_SUFFIX}"));
    crate::fsutil::atomic::replace_atomically(
        &path,
        &serde_json::to_vec(&record)?,
        ReplaceOptions {
            permissions: Permissions::Temporary,
            sync: true,
        },
    )?;
    Ok(path)
}

/// Reading what a space saved, which the daemon answers requests with.
pub trait SavedExt: Sized {
    /// What the space saved: the stopped agents and last sessions `listed`
    /// names, as the store records them, read from their files, and the
    /// stopped commands its files keep.
    fn listed(paths: &Paths, space_id: &SpaceId, listed: &[SavedFile]) -> Result<Self>;

    /// The stopped agents and last sessions `listed` names, read from their
    /// files, without the stopped commands, whose files one that cannot be
    /// read would fail.
    fn agents_listed(paths: &Paths, space_id: &SpaceId, listed: &[SavedFile]) -> Self;

    /// What the space saved, as its files list it, for a process that reads
    /// no store.
    fn from_files(paths: &Paths, space_id: &SpaceId) -> Result<Self>;
}

impl SavedExt for Saved {
    fn listed(paths: &Paths, space_id: &SpaceId, listed: &[SavedFile]) -> Result<Self> {
        Ok(Self {
            commands: saved_commands(paths, space_id)?,
            ..Self::agents_listed(paths, space_id, listed)
        })
    }

    fn agents_listed(paths: &Paths, space_id: &SpaceId, listed: &[SavedFile]) -> Self {
        let mut saved = Self::default();
        for file in listed {
            let path = file.path(paths, space_id);
            match file.kind {
                SavedKind::Stopped => saved.agents.push(stopped_agent(file, path)),
                SavedKind::LastSession => saved.sessions.push(last_session(file, path)),
            }
        }
        saved
    }

    fn from_files(paths: &Paths, space_id: &SpaceId) -> Result<Self> {
        Self::listed(paths, space_id, &saved_files(paths, space_id)?)
    }
}

/// The stopped commands the space's files keep, by execution.
fn saved_commands(paths: &Paths, space_id: &SpaceId) -> Result<Vec<SavedCommand>> {
    let entries = match std::fs::read_dir(paths.space_state(space_id)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut commands = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let Some(id) = (path.file_name().and_then(|name| name.to_str()))
            .and_then(|name| name.strip_suffix(COMMAND_SUFFIX))
        else {
            continue;
        };
        let record: CommandRecord = serde_json::from_slice(&std::fs::read(&path)?)
            .with_context(|| format!("read {}", path.display()))?;
        commands.push(SavedCommand {
            id: ExecutionId::from(id.to_owned()),
            path,
            argv: record.argv,
        });
    }
    commands.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(commands)
}

/// The stopped agent `file` lists, whose record is at `path`.
fn stopped_agent(file: &SavedFile, path: PathBuf) -> SavedSession {
    let record = Record::load(&path).ok().flatten();
    SavedSession {
        stopped_at: file.stopped_at,
        agent: record.as_ref().map(|record| record.agent.clone()),
        stop_reason: record
            .as_ref()
            .and_then(|record| record.stop_reason.clone()),
        idle: record.as_ref().is_some_and(Record::between_turns),
        waits_in_wrapper: record.as_ref().is_some_and(waits),
        origin: record.and_then(|record| record.origin),
        id: file.execution.clone(),
        path,
    }
}

/// The last session `file` lists, saved at `path`, whose agent exited, so
/// it stopped neither idle nor for a reason Shoal knows.
fn last_session(file: &SavedFile, path: PathBuf) -> SavedSession {
    let last = LastSession::load(&path).ok().flatten();
    SavedSession {
        stopped_at: file.stopped_at,
        agent: last.as_ref().map(|last| last.agent.clone()),
        stop_reason: None,
        idle: false,
        waits_in_wrapper: false,
        origin: last.and_then(|last| last.origin),
        id: file.execution.clone(),
        path,
    }
}

/// Whether a live wrapper waits to restore the agent of `record`.
pub(super) fn waits(record: &Record) -> bool {
    (record.waiting.as_ref()).is_some_and(|wrapper| identity::alive(wrapper).unwrap_or(false))
}

/// Whether any workspace has stopped work that waits for `shoal resume`;
/// readable while the daemon is down.
pub fn any_pending(paths: &Paths) -> bool {
    let Ok(entries) = std::fs::read_dir(paths.spaces_state()) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry.file_name().to_str().is_some_and(|id| {
            let saved = Saved::from_files(paths, &SpaceId::from(id.to_owned()));
            saved.is_ok_and(|saved| saved.is_restorable())
        })
    })
}

/// Whether the space's files keep a stopped agent or command, which is
/// unfinished work even when its Git tree is clean; readable while the
/// daemon is down.
pub fn pending(paths: &Paths, space_id: &SpaceId) -> Result<bool> {
    Ok(pending_except(&Saved::from_files(paths, space_id)?, |_| {
        false
    }))
}

/// Whether `saved` keeps a stopped agent or command of an execution other
/// than those `excepted` selects.
pub fn pending_except(saved: &Saved, excepted: impl Fn(&ExecutionId) -> bool) -> bool {
    let agents = saved.agents.iter().map(|agent| &agent.id);
    let commands = saved.commands.iter().map(|command| &command.id);
    agents.chain(commands).any(|execution| !excepted(execution))
}
