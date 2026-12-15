//! Picking the stopped agent or last session of a space to restore.
use anyhow::{Result, bail};
use shoal_core::execution::recovery::{Saved, SavedSession};

use super::Resuming;

pub(super) fn select_agent(resuming: &impl Resuming, saved: &Saved) -> Result<SavedSession> {
    select(saved, |agents, labels| resuming.pick_agent(agents, labels))
}

fn select(
    saved: &Saved,
    pick: impl FnOnce(&[SavedSession], &[String]) -> Result<SavedSession>,
) -> Result<SavedSession> {
    let stopped = saved.agents.as_slice();
    let (agents, labels): (&[_], Vec<_>) = match (stopped, saved.sessions.as_slice()) {
        ([], []) => bail!("no saved agent to resume"),
        ([], [session]) => return Ok(session.clone()),
        ([agent], _) => return Ok(agent.clone()),
        ([], sessions) => (sessions, sessions.iter().map(session_label).collect()),
        (agents, _) => (agents, agents.iter().map(agent_label).collect()),
    };
    pick(agents, &labels)
}

/// How the agent picker names a stopped agent: its name, when it stopped,
/// why when known, and whether it was interrupted mid-turn or idle.
fn agent_label(agent: &SavedSession) -> String {
    let mut label = session_label(agent);
    if let Some(reason) = &agent.cause {
        label.push_str(&format!(" ({reason})"));
    }
    label.push_str(if agent.idle {
        ", idle"
    } else {
        ", interrupted"
    });
    label
}

/// How the agent picker names a last session: its agent and when it stopped.
fn session_label(session: &SavedSession) -> String {
    let mut label =
        (session.agent.as_ref()).map_or_else(|| "agent".to_owned(), ToString::to_string);
    if let Some(stopped) = session.stopped_at {
        label.push_str(&format!(", stopped {}", stopped.local_minutes()));
    }
    label
}

#[cfg(test)]
mod tests;
