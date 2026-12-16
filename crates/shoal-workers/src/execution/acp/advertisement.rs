use serde_json::Value;
use shoal_core::execution::recovery;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::paths::{ACP_SESSIONS, Paths};

use super::session_file;

/// What the agent that ran `session` advertised, as the last answer to
/// its `initialize` request in the session's file records it, whichever
/// space's directory holds the file; none without a record. Agents choose
/// their session IDs, so two spaces can hold files of one ID: where their
/// records disagree, none, and the wrapper finds out from the agent.
pub(crate) fn recorded_advertisement(
    paths: &Paths,
    session: &AgentSessionId,
) -> Option<shoal_acp::Advertised> {
    let id = session.as_str();
    if !recovery::valid_session(id) {
        return None;
    }
    let spaces = std::fs::read_dir(paths.state.join(ACP_SESSIONS)).ok()?;
    let recorded = (spaces.flatten())
        .map(|space| session_file::path(&space.path(), id))
        .filter_map(|file| std::fs::read_to_string(file).ok())
        .filter_map(|lines| last_advertisement(&lines));
    agreed(recorded)
}

/// The one advertisement all of `recorded` agree on; none for none or for
/// any two that differ.
fn agreed(
    mut recorded: impl Iterator<Item = shoal_acp::Advertised>,
) -> Option<shoal_acp::Advertised> {
    let first = recorded.next()?;
    recorded.all(|other| other == first).then_some(first)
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
