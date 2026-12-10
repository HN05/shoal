//! Parsing the files of an agent tool's session into events, from the bytes
//! a follow of the session delivers. It does no I/O, so it builds for any
//! target, `wasm32-unknown-unknown` included.
mod acp;
mod body;
mod claude;
mod codex;
mod events;
mod files;
mod json;
mod pages;
mod session;
#[cfg(test)]
mod test_support;

use std::path::Path;

pub use acp::Acp;
pub use body::{Body, INLINE, output_text};
pub use claude::ClaudeCode;
pub use codex::Codex;
pub use events::{Event, EventKind, TokenUsage};
pub use pages::{PAGE, Page, PageRecords};
pub use session::Session;

/// An agent tool's format: how it writes each file of a session, and what
/// each record of them means. Each tool implements it, so no code chooses
/// by the kind of tool.
pub trait Tool: Send {
    /// How `file`, a path in the tool's session directory, holds records.
    fn framing(&self, file: &Path) -> Framing;

    /// The events of `record`, a record of `file`. A record it does not
    /// recognise becomes [`EventKind::Other`]: a new record type or field
    /// never fails the session.
    fn record(&mut self, file: &Path, record: &json::Json) -> Record;

    /// Forget what it kept of `file`, which its tool wrote anew.
    fn reset(&mut self, file: &Path);
}

/// How a session file holds its records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    /// One JSON record per line, appended as the session goes on.
    Lines,
    /// One JSON document, read once it is whole.
    Document,
    /// Nothing that makes events, such as a large tool result's text.
    Ignored,
}

/// What one record brings.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Record {
    /// When the tool wrote it, as the record states it.
    pub timestamp: Option<String>,
    pub events: Vec<EventKind>,
}
