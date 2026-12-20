use crate::base64_bytes::Base64;
use crate::space_names::SpaceName;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

states!(FileSource {
    Message => "message",
    Added => "added",
    Result => "result",
    Alert => "alert",
    Thread => "thread",
    Handoff => "handoff",
    Pasted => "pasted",
});

states!(UploadSource {
    Added => "added",
    Pasted => "pasted",
});

impl From<UploadSource> for FileSource {
    fn from(source: UploadSource) -> Self {
        match source {
            UploadSource::Added => Self::Added,
            UploadSource::Pasted => Self::Pasted,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionCopy {
    pub agent: crate::agent::Agent,
    pub session: shoal_ids::agent_session_ids::AgentSessionId,
    pub integration: crate::integrations::IntegrationKind,
    pub file: PathBuf,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub transcript: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Attacher {
    User,
    Agent {
        agent: crate::agent::Agent,
        execution: ExecutionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<shoal_ids::agent_session_ids::AgentSessionId>,
    },
}

pub const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;

pub fn check_path(path: &Path) -> Result<()> {
    let shown = path.display();
    ensure!(path.is_absolute(), "{shown}: give an absolute path");
    let metadata = std::fs::metadata(path).with_context(|| format!("read {shown}"))?;
    ensure!(metadata.is_file(), "{shown} is not a file");
    ensure!(
        metadata.len() <= MAX_FILE_BYTES,
        "{shown}: attached files must be at most {} MiB",
        MAX_FILE_BYTES / 1024 / 1024
    );
    Ok(())
}

/// The most files one completion hands back, which keeps the completion that
/// lists their copies to one protocol frame.
pub const MAX_RESULTS: usize = 64;

pub fn check_results(results: &[NewFile]) -> Result<()> {
    ensure!(
        results.len() <= MAX_RESULTS,
        "hand back at most {MAX_RESULTS} files with one completion"
    );
    Ok(())
}

/// The most files one alert or post sends, which keeps one with the
/// paths of Shoal's copies to a small part of a protocol frame, so listings
/// of several still fit one response.
pub const MAX_SENT: usize = 20;

pub fn check_sent(files: &[NewFile]) -> Result<()> {
    ensure!(
        files.len() <= MAX_SENT,
        "send at most {MAX_SENT} files with one alert or post"
    );
    Ok(())
}

pub fn missing_selection(files: &[AttachedFile], names: &[String], ids: &[i64]) -> Vec<String> {
    names
        .iter()
        .filter(|name| !files.iter().any(|file| file.name == **name))
        .cloned()
        .chain(
            ids.iter()
                .filter(|id| !files.iter().any(|file| file.id == **id))
                .map(|id| format!("number {id}")),
        )
        .collect()
}

pub fn selected<'a>(
    files: &'a [AttachedFile],
    names: &[String],
    ids: &[i64],
) -> Result<Vec<&'a AttachedFile>> {
    let missing = missing_selection(files, names, ids);
    ensure!(
        missing.is_empty(),
        "no attached file {}",
        missing.join(", ")
    );
    let all = names.is_empty() && ids.is_empty();
    Ok((files.iter())
        .filter(|file| all || names.contains(&file.name) || ids.contains(&file.id))
        .collect())
}

/// A file to attach, by absolute path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NewFile {
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

impl From<PathBuf> for NewFile {
    fn from(path: PathBuf) -> Self {
        Self { path, title: None }
    }
}

impl NewFile {
    pub fn check(&self) -> Result<()> {
        self.title
            .as_deref()
            .map_or(Ok(()), crate::validate::file_title)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FileBytes {
    Data(Base64),
    /// The copy's end, the answer's last frame.
    End,
}

impl FileBytes {
    pub fn data(bytes: &[u8]) -> Self {
        Self::Data(Base64::encode(bytes))
    }

    pub fn bytes(&self) -> Result<Option<Vec<u8>>> {
        match self {
            Self::Data(data) => Ok(Some(data.decode()?)),
            Self::End => Ok(None),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FetchedDirectory {
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum KeptCopy {
    Here { path: PathBuf },
    Elsewhere { machine: String },
}

impl KeptCopy {
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::Here { path } => Some(path),
            Self::Elsewhere { .. } => None,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Here { path } => path.display().to_string(),
            Self::Elsewhere { machine } => format!("on machine {machine}"),
        }
    }

    pub fn kept_on(&mut self, machine: &str) {
        if let Self::Here { .. } = self {
            *self = Self::Elsewhere {
                machine: machine.to_owned(),
            };
        }
    }

    pub fn is_on(&self, machine: &str) -> bool {
        matches!(self, Self::Elsewhere { machine: on } if on == machine)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SentFile {
    pub id: i64,
    pub space: SpaceId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(flatten)]
    pub copy: KeptCopy,
}

impl From<&AttachedFile> for SentFile {
    fn from(file: &AttachedFile) -> Self {
        Self {
            id: file.id,
            space: file.space.id.clone(),
            name: file.name.clone(),
            title: file.title.clone(),
            copy: file.copy.clone(),
        }
    }
}

impl SentFile {
    pub fn path(&self) -> Option<&Path> {
        self.copy.path()
    }

    pub fn shown(&self) -> String {
        match &self.copy {
            KeptCopy::Here { path } => path.display().to_string(),
            elsewhere => format!(
                "{} {} (shoal files cp {} --id {})",
                self.name,
                elsewhere.label(),
                self.space,
                self.id
            ),
        }
    }
}

pub fn paths_here(files: &[SentFile]) -> Vec<PathBuf> {
    (files.iter())
        .filter_map(|file| file.copy.path().map(Path::to_path_buf))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AttachedTo {
    pub id: SpaceId,
    pub name: SpaceName,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AttachedFile {
    pub id: i64,
    pub space: AttachedTo,
    pub source: FileSource,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(flatten)]
    pub copy: KeptCopy,
    pub bytes: u64,
    pub created_at: crate::time::UnixTime,
    pub attached_by: Attacher,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionCopy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<crate::time::UnixTime>,
}

impl AttachedFile {
    pub fn path(&self) -> Option<&Path> {
        self.copy.path()
    }
}

#[cfg(test)]
mod tests;
