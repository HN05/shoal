//! The subagents a Claude Code session started. Each has a transcript
//! `agent-<id>.jsonl` and a description `agent-<id>.meta.json` under the
//! session directory's `subagents`, directly or in a workflow's directory
//! there; the tool call that started it tells its ID in its result.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use crate::{EventKind, json::Json};

const DIRECTORY: &str = "subagents";
const PREFIX: &str = "agent-";
const DESCRIPTION: &str = ".meta.json";

/// The subagents it told of, by ID, so that each is told once until the
/// file that told it starts over, or its description corrects it.
#[derive(Debug, Default)]
pub(super) struct Subagents {
    told: HashMap<String, Told>,
}

#[derive(Debug)]
struct Told {
    teller: PathBuf,
    source: Source,
    subagent: EventKind,
}

/// What tells of a subagent, least sure first: the result of the call that
/// started it implies where its transcript is, its description states it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Result,
    Description,
}

/// Whether `file` describes a subagent.
pub(super) fn is_description(file: &Path) -> bool {
    in_directory(file) && description_id(file).is_some()
}

impl Subagents {
    /// The subagent `description`, the contents of `file`, describes.
    pub(super) fn described(&mut self, file: &Path, description: &Json) -> Vec<EventKind> {
        let Some(id) = description_id(file) else {
            return Vec::new();
        };
        let subagent = EventKind::Subagent {
            id: id.to_owned(),
            tool_call: description.string("toolUseId"),
            name: description.string("description"),
            transcript: Some(file.with_file_name(format!("{PREFIX}{id}.jsonl"))),
            described: true,
        };
        self.tell(file, Source::Description, subagent)
            .into_iter()
            .collect()
    }

    /// The subagent whose start `result`, a tool result of `record` in the
    /// transcript `file`, reports.
    pub(super) fn started(
        &mut self,
        file: &Path,
        record: &Json,
        result: &Json,
    ) -> Option<EventKind> {
        let started = record.get("toolUseResult")?;
        let id = started.string("agentId")?;
        let subagent = EventKind::Subagent {
            transcript: Some(transcript(file, &id)),
            id,
            tool_call: result.string("tool_use_id"),
            name: started.string("description"),
            described: false,
        };
        self.tell(file, Source::Result, subagent)
    }

    /// Forget the subagents `file` told of.
    pub(super) fn reset(&mut self, file: &Path) {
        self.told.retain(|_, told| told.teller != file);
    }

    /// `subagent`, which `file` tells as `source` does, unless it was told
    /// so already or by a surer source.
    fn tell(&mut self, file: &Path, source: Source, subagent: EventKind) -> Option<EventKind> {
        let EventKind::Subagent { id, .. } = &subagent else {
            return None;
        };
        let news = self
            .told
            .get(id)
            .is_none_or(|told| source > told.source && told.subagent != subagent);
        if !news {
            return None;
        }
        let told = Told {
            teller: file.to_owned(),
            source,
            subagent: subagent.clone(),
        };
        self.told.insert(id.clone(), told);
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
