use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent::Agent;
use shoal_protocol::files::{Attacher, FileSource, KeptCopy, SentFile, SessionCopy};
use shoal_protocol::integrations::IntegrationKind;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::time::UnixTime;

use crate::kinds::Index;
use crate::{Key, State};
use shoal_protocol::subscriptions::changes::Affected;

crate::stored_record! {
    /// Stays while the space or its removal keeps it.
    pub SpaceFileKind(SpaceFileRow) kind space_files {
        const UNIQUE: &'static [Index<SpaceFileRow>] = &[FILE_BY_PATH];
        const INDEXES: &'static [Index<SpaceFileRow>] = &[FILES_BY_SPACE, FILES_BY_PARENT];

        fn key(file: &SpaceFileRow) -> Key {
            Key::new(file.id.to_string())
        }

        fn space(file: &SpaceFileRow) -> Option<SpaceId> {
            Some(file.space_id.clone())
        }

        fn affects(_state: &State, file: &SpaceFileRow) -> Vec<Affected> {
            vec![Affected::Space(file.space_id.clone()), Affected::File(file.path.clone())]
        }
    }
    schema = crate::CORE;
    writer = pub SpaceFileWriter;
    samples = tests::rows();
}

crate::stored_record! {
    pub RemovedFilesKind(RemovedFiles) kind removed_space_files {
        fn key(files: &RemovedFiles) -> Key {
            Key::new(files.space_id.as_str())
        }

        fn space(files: &RemovedFiles) -> Option<SpaceId> {
            Some(files.space_id.clone())
        }
    }
    schema = crate::CORE;
    writer = pub RemovedFilesWriter;
    samples = tests::removed();
}

pub struct ChangedPaths;

impl crate::watches::Route for ChangedPaths {
    type Source = SpaceFileKind;
    type Target = SpaceFileKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        [before, after]
            .into_iter()
            .filter_map(|state| state.get::<SpaceFileKind>(key))
            .filter_map(FILE_BY_PATH.key)
            .collect()
    }
}

pub const FILE_BY_PATH: Index<SpaceFileRow> = Index {
    name: "by_path",
    key: |file| Some(Key::new(file.path.to_string_lossy())),
};

pub const FILES_BY_SPACE: Index<SpaceFileRow> = Index {
    name: "by_space",
    key: |file| Some(Key::new(file.space_id.as_str())),
};

pub const FILES_BY_PARENT: Index<SpaceFileRow> = Index {
    name: "by_parent",
    key: |file| Some(Key::new(file.parent_id.as_str())),
};

/// Under the parent and home its space had as it attached the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpaceFileRow {
    pub id: i64,
    pub space_id: SpaceId,
    /// Space 0 for a top-level space.
    pub parent_id: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<RepositoryId>,
    /// The directory a space without a repository ran in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_dir: Option<PathBuf>,
    pub path: PathBuf,
    pub attached_by: StoredAttacher,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<StoredSessionCopy>,
    #[serde(flatten)]
    pub record: StoredSpaceFile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RemovedFiles {
    pub space_id: SpaceId,
    pub expires_at: UnixTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StoredAttacher {
    User,
    Agent {
        agent: Agent,
        execution: ExecutionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<AgentSessionId>,
    },
}

impl From<Attacher> for StoredAttacher {
    fn from(attacher: Attacher) -> Self {
        match attacher {
            Attacher::User => Self::User,
            Attacher::Agent {
                agent,
                execution,
                session,
            } => Self::Agent {
                agent,
                execution,
                session,
            },
        }
    }
}

impl From<StoredAttacher> for Attacher {
    fn from(attacher: StoredAttacher) -> Self {
        match attacher {
            StoredAttacher::User => Self::User,
            StoredAttacher::Agent {
                agent,
                execution,
                session,
            } => Self::Agent {
                agent,
                execution,
                session,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredSessionCopy {
    agent: Agent,
    session: AgentSessionId,
    integration: IntegrationKind,
    file: PathBuf,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    transcript: bool,
}

impl From<SessionCopy> for StoredSessionCopy {
    fn from(copy: SessionCopy) -> Self {
        let SessionCopy {
            agent,
            session,
            integration,
            file,
            transcript,
        } = copy;
        Self {
            agent,
            session,
            integration,
            file,
            transcript,
        }
    }
}

impl From<StoredSessionCopy> for SessionCopy {
    fn from(copy: StoredSessionCopy) -> Self {
        let StoredSessionCopy {
            agent,
            session,
            integration,
            file,
            transcript,
        } = copy;
        Self {
            agent,
            session,
            integration,
            file,
            transcript,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredSpaceFile {
    /// The name of its space: the one it has, or the last it had.
    pub space: SpaceName,
    pub source: FileSource,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub bytes: u64,
    pub created_at: UnixTime,
}

/// While it is kept.
pub fn file(state: &crate::State, id: i64) -> Option<&SpaceFileRow> {
    state.get::<SpaceFileKind>(&Key::new(id.to_string()))
}

/// While it is kept.
pub fn file_at<'a>(state: &'a crate::State, path: &std::path::Path) -> Option<&'a SpaceFileRow> {
    let key = Key::new(path.to_string_lossy());
    state.find::<SpaceFileKind>(&FILE_BY_PATH, &key).next()
}

/// Oldest first.
pub fn files(state: &crate::State) -> Vec<&SpaceFileRow> {
    let mut files: Vec<&SpaceFileRow> = state.all::<SpaceFileKind>().collect();
    files.sort_by_key(|file| file.id);
    files
}

pub(crate) fn has_files(state: &crate::State, space: &SpaceId) -> bool {
    state
        .find::<SpaceFileKind>(&FILES_BY_SPACE, &Key::new(space.as_str()))
        .next()
        .is_some()
}

/// Oldest first.
pub fn files_of<'a>(state: &'a crate::State, space: &SpaceId) -> Vec<&'a SpaceFileRow> {
    let key = Key::new(space.as_str());
    let mut files: Vec<&SpaceFileRow> =
        state.find::<SpaceFileKind>(&FILES_BY_SPACE, &key).collect();
    files.sort_by_key(|file| file.id);
    files
}

pub fn files_below<'a>(state: &'a crate::State, parent: &SpaceId) -> Vec<&'a SpaceFileRow> {
    let key = Key::new(parent.as_str());
    state
        .find::<SpaceFileKind>(&FILES_BY_PARENT, &key)
        .collect()
}

pub fn removed_files<'a>(state: &'a crate::State, space: &SpaceId) -> Option<&'a RemovedFiles> {
    state.get::<RemovedFilesKind>(&Key::new(space.as_str()))
}

impl SpaceFileRow {
    pub fn sent(&self) -> SentFile {
        SentFile {
            id: self.id,
            space: self.space_id.clone(),
            name: self.record.name.clone(),
            title: self.record.title.clone(),
            copy: KeptCopy::Here {
                path: self.path.clone(),
            },
        }
    }
}

#[cfg(test)]
mod tests;
