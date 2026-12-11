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

pub trait Tool: Send {
    fn framing(&self, file: &Path) -> Framing;

    /// A record it does not recognise becomes [`EventKind::Other`]: a new
    /// record type or field never fails the session.
    fn record(&mut self, file: &Path, record: &json::Json) -> Record;

    fn reset(&mut self, file: &Path);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    Lines,
    Document,
    Ignored,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Record {
    pub timestamp: Option<String>,
    pub events: Vec<EventKind>,
}
