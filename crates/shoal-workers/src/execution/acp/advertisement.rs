use serde_json::Value;
use shoal_core::execution::recovery;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::paths::{ACP_SESSIONS, Paths};

use super::session_file;

/// What the agent that ran `session` advertised, as the last answer to
/// its `initialize` request in the session's file records it, whichever
/// space's directory holds the file; none without a record.
pub(crate) fn recorded_advertisement(
    paths: &Paths,
    session: &AgentSessionId,
) -> Option<shoal_acp::Advertised> {
    let id = session.as_str();
    if !recovery::valid_session(id) {
        return None;
    }
    let spaces = std::fs::read_dir(paths.state.join(ACP_SESSIONS)).ok()?;
    let file = (spaces.flatten())
        .map(|space| session_file::path(&space.path(), id))
        .find(|file| file.is_file())?;
    last_advertisement(&std::fs::read_to_string(file).ok()?)
}

/// What the last `initialize` answer among a session file's `lines`
/// advertised.
fn last_advertisement(lines: &str) -> Option<shoal_acp::Advertised> {
    (lines.lines().rev())
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|line| line["method"] == "initialize" && line.get("result").is_some())
        .and_then(|line| shoal_acp::Advertised::recorded(&line["result"]))
}

#[cfg(test)]
mod tests;
