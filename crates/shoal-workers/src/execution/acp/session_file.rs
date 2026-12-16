//! The file of an ACP agent's conversation, `<session>.jsonl` in its space's
//! directory of them, whose format `agent-sessions` reads: a JSON line per
//! message. The agent streams the text of a message in chunks, which go in
//! one line once the message ends.
use std::{
    fs::File,
    io::Write as _,
    path::{Path, PathBuf},
};

use serde_json::Value;

/// The updates that stream a message's text in chunks.
const CHUNKS: &[&str] = &[
    "agent_message_chunk",
    "agent_thought_chunk",
    "user_message_chunk",
];

/// The file of session `id` among those in `directory`.
pub(super) fn path(directory: &Path, id: &str) -> PathBuf {
    directory.join(format!("{id}.jsonl"))
}

/// The session file, which takes lines before the session's ID names it.
pub(super) struct SessionFile {
    directory: PathBuf,
    lines: Lines,
    sink: Sink,
}

enum Sink {
    /// The lines before the session's ID names the file.
    Waiting(Vec<Value>),
    Open(File),
    /// A file that could not be opened, or a session without an ID that
    /// names a file.
    Closed,
}

impl SessionFile {
    /// The file of a session in `directory`, once [`Self::open`] names it.
    pub(super) fn new(directory: &Path) -> Self {
        Self {
            directory: directory.to_owned(),
            lines: Lines::default(),
            sink: Sink::Waiting(Vec::new()),
        }
    }

    /// Write to the file of session `id` from now on, after the lines that
    /// waited for it; nowhere, when `id` names no file.
    pub(super) fn open(&mut self, id: Option<&str>) {
        let Sink::Waiting(waiting) = std::mem::replace(&mut self.sink, Sink::Closed) else {
            return;
        };
        let Some(id) = id else {
            return;
        };
        let path = path(&self.directory, id);
        let opened = std::fs::create_dir_all(&self.directory).and_then(|()| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
        });
        match opened {
            Ok(file) => {
                self.sink = Sink::Open(file);
                self.write(waiting);
            }
            Err(error) => eprintln!("shoal: cannot write {}: {error}", path.display()),
        }
    }

    /// Write `line`, a message of the conversation, once it is whole.
    pub(super) fn record(&mut self, line: Value) {
        let whole = self.lines.take(line);
        self.write(whole);
    }

    /// Write the message whose chunks it holds, as the session ends.
    pub(super) fn finish(&mut self) {
        let whole = self.lines.finish().into_iter().collect();
        self.write(whole);
    }

    fn write(&mut self, lines: Vec<Value>) {
        match &mut self.sink {
            Sink::Waiting(waiting) => waiting.extend(lines),
            Sink::Open(file) => {
                for line in lines {
                    if let Err(error) = writeln!(file, "{line}") {
                        eprintln!("shoal: cannot write the session file: {error}");
                    }
                }
            }
            Sink::Closed => {}
        }
    }
}

/// The lines of a conversation, each message's chunks joined in one.
#[derive(Debug, Default)]
struct Lines {
    /// The line of the message whose chunks arrive, with what tells its
    /// chunks.
    streamed: Option<(Value, Chunks)>,
}

/// What tells the chunks of one message: their update, and the message's
/// ID where the agent gives one.
#[derive(Debug, PartialEq, Eq)]
struct Chunks {
    update: String,
    message: Option<String>,
}

impl Lines {
    /// The whole lines that `line` completes: none while it continues the
    /// message whose chunks arrive, else that message's line, then `line`
    /// unless it starts another message.
    fn take(&mut self, line: Value) -> Vec<Value> {
        let Some(chunks) = chunks_of(&line) else {
            return self.finish().into_iter().chain([line]).collect();
        };
        match &mut self.streamed {
            Some((streamed, of)) if *of == chunks => {
                append_text(streamed, &line);
                Vec::new()
            }
            _ => self
                .streamed
                .replace((line, chunks))
                .map(|(ended, _)| ended)
                .into_iter()
                .collect(),
        }
    }

    /// The line of the message whose chunks arrived, which ends.
    fn finish(&mut self) -> Option<Value> {
        self.streamed.take().map(|(line, _)| line)
    }
}

/// What tells the chunks of the message `line` streams the text of; none
/// for a line that is no such chunk.
fn chunks_of(line: &Value) -> Option<Chunks> {
    if line["method"] != "session/update" {
        return None;
    }
    let update = &line["params"]["update"];
    let kind = update["sessionUpdate"].as_str()?;
    let text = update["content"]["type"] == "text" && update["content"]["text"].is_string();
    (CHUNKS.contains(&kind) && text).then(|| Chunks {
        update: kind.to_owned(),
        message: update["messageId"].as_str().map(str::to_owned),
    })
}

/// Add the text of `chunk` to that of `streamed`.
fn append_text(streamed: &mut Value, chunk: &Value) {
    let text = chunk["params"]["update"]["content"]["text"]
        .as_str()
        .unwrap_or_default();
    if let Value::String(streamed) = &mut streamed["params"]["update"]["content"]["text"] {
        streamed.push_str(text);
    }
}

#[cfg(test)]
mod tests;
