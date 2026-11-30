//! The subagents a Claude Code session started. Each has a transcript
//! `agent-<id>.jsonl` and a description `agent-<id>.meta.json` under the
//! session directory's `subagents`, directly or in a workflow's directory
//! there; the tool call that started it tells its ID in its result.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::{
    EventKind,
    json::{owned, string},
};

const DIRECTORY: &str = "subagents";
const PREFIX: &str = "agent-";
const DESCRIPTION: &str = ".meta.json";

/// The subagents it told of, each with the file that told it, so that
/// each is told once until that file starts over.
#[derive(Debug, Default)]
pub(super) struct Subagents {
    told: HashMap<String, PathBuf>,
}

/// Whether `file` describes a subagent.
pub(super) fn is_description(file: &Path) -> bool {
    in_directory(file) && description_id(file).is_some()
}

impl Subagents {
    /// The subagent `description`, the contents of `file`, describes.
    pub(super) fn described(&mut self, file: &Path, description: &Value) -> Vec<EventKind> {
        let Some(id) = description_id(file) else {
            return Vec::new();
        };
        let subagent = EventKind::Subagent {
            id: id.to_owned(),
            tool_call: owned(description, "toolUseId"),
            name: owned(description, "description"),
            file: Some(file.with_file_name(format!("{PREFIX}{id}.jsonl"))),
        };
        self.tell(file, subagent).into_iter().collect()
    }

    /// The subagent whose start `result`, a tool result of `record` in the
    /// transcript `file`, reports.
    pub(super) fn started(
        &mut self,
        file: &Path,
        record: &Value,
        result: &Value,
    ) -> Option<EventKind> {
        let started = record.get("toolUseResult")?;
        let id = string(started, "agentId")?;
        let subagent = EventKind::Subagent {
            id: id.to_owned(),
            tool_call: owned(result, "tool_use_id"),
            name: owned(started, "description"),
            file: Some(transcript(file, id)),
        };
        self.tell(file, subagent)
    }

    /// Forget the subagents `file` told of.
    pub(super) fn reset(&mut self, file: &Path) {
        self.told.retain(|_, teller| teller != file);
    }

    fn tell(&mut self, file: &Path, subagent: EventKind) -> Option<EventKind> {
        let EventKind::Subagent { id, .. } = &subagent else {
            return None;
        };
        if self.told.contains_key(id) {
            return None;
        }
        self.told.insert(id.clone(), file.to_owned());
        Some(subagent)
    }
}

/// The transcript of subagent `id` of the session whose transcript, or a
/// subagent's, is `file`.
fn transcript(file: &Path, id: &str) -> PathBuf {
    let directory = if in_directory(file) {
        file.parent().map(Path::to_owned).unwrap_or_default()
    } else {
        file.with_extension("").join(DIRECTORY)
    };
    directory.join(format!("{PREFIX}{id}.jsonl"))
}

/// Whether `file` lies under a session's subagent directory.
fn in_directory(file: &Path) -> bool {
    file.parent()
        .is_some_and(|parent| parent.iter().any(|name| name == DIRECTORY))
}

/// The ID of the subagent `file` describes, when it is a description.
fn description_id(file: &Path) -> Option<&str> {
    let name = file.file_name()?.to_str()?;
    name.strip_prefix(PREFIX)?.strip_suffix(DESCRIPTION)
}
