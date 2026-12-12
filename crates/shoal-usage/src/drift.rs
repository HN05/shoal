use std::path::PathBuf;

use agent_sessions::{Event, EventKind};
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::{
    alerts::{About, AlertKind, NewAlert},
    notifications,
};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_store::{Key, State, Write};
use shoal_time::UnixTime;

use crate::{follow_ups::FollowUps, record::Tool};

shoal_store::stored_record! {
    /// A tool version whose session gained assistant messages but no
    /// usage, which the user was alerted of.
    pub(crate) DriftKind(Drift) kind usage_drifts {
        fn key(drift: &Drift) -> Key {
            key(&drift.tool)
        }
    }
    schema = crate::migrations::SCHEMA;
    writer = DriftWriter;
    samples = vec![
        Drift {
            tool: Tool {
                name: "claude".to_owned(),
                version: None,
            },
            session: AgentSessionId::from("0b7f2c4e-1d3a-4c5b-9e8f-7a6b5c4d3e2f"),
            at: UnixTime::from_seconds(1_797_000_000),
        },
        Drift {
            tool: Tool {
                name: "codex".to_owned(),
                version: Some("0.98.0".to_owned()),
            },
            session: AgentSessionId::from("019a2b3c-4d5e-7f60-8a9b-0c1d2e3f4a5b"),
            at: UnixTime::from_seconds(1_797_000_060),
        },
    ];
}

/// The first session of a tool version that gained assistant messages but
/// no usage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Drift {
    pub tool: Tool,
    pub session: AgentSessionId,
    /// When a reading found it.
    pub at: UnixTime,
}

/// What a session's files gained over the stretch a step judges.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Gained {
    assistant: bool,
    usage: bool,
}

/// What the main agent's file of a session gained that no step judged
/// yet, by the turn whose prompt began it. A subagent may run on past its
/// caller's turn, so its files wait for no turn's end; the main agent's
/// file shows the same format.
#[derive(Debug)]
pub(crate) struct Pending {
    /// The file of the session's main agent.
    main: PathBuf,
    /// The turns before `latest`; the first holds what came before any
    /// prompt it read.
    earlier: Vec<Turn>,
    latest: Turn,
}

/// What a session gained in one turn.
#[derive(Debug, Default)]
struct Turn {
    /// When its tool wrote its prompt.
    began: Option<UnixTime>,
    /// Whether it continues a turn whose start the reading left out or
    /// judged already: what came before the first prompt it read, or after
    /// a step that judged every turn. It judges nothing, since a tool does
    /// not repeat a response's usage on its later blocks.
    continued: bool,
    gained: Gained,
}

impl Turn {
    /// What comes before the next prompt, in a turn the reading did not
    /// read from its start or judged already.
    fn continued() -> Self {
        Self {
            continued: true,
            ..Self::default()
        }
    }
}

impl Pending {
    /// What the session whose main agent writes `main` gained, before any
    /// reading.
    pub fn new(main: PathBuf) -> Self {
        Self {
            main,
            earlier: Vec::new(),
            latest: Turn::continued(),
        }
    }

    /// Take `events`, as the tool's files hold them.
    pub fn read<'e>(&mut self, events: impl IntoIterator<Item = &'e Event>) {
        for event in events.into_iter().filter(|event| event.file == self.main) {
            match event.kind {
                EventKind::UserMessage { .. } => {
                    let began = (event.timestamp.as_deref()).and_then(UnixTime::from_rfc3339);
                    let next = Turn {
                        began,
                        ..Turn::default()
                    };
                    self.earlier.push(std::mem::replace(&mut self.latest, next));
                }
                EventKind::AssistantText { .. }
                | EventKind::Thinking { .. }
                | EventKind::ToolCall { .. } => self.latest.gained.assistant = true,
                EventKind::Usage(_) => self.latest.gained.usage = true,
                _ => {}
            }
        }
    }

    /// What it gained of the turn that ended at `ended`, and of the turns
    /// before it. A turn whose prompt came in that second or later waits
    /// for its own end, whole, since its usage may not be written yet.
    pub fn take_until(&mut self, ended: UnixTime) -> Gained {
        let mut turns = self.take_turns();
        let later = (turns.iter())
            .position(|turn| turn.began.is_some_and(|began| began >= ended))
            .unwrap_or(turns.len());
        let mut waiting = turns.split_off(later);
        if let Some(latest) = waiting.pop() {
            self.latest = latest;
            self.earlier = waiting;
        }
        Gained::of(&turns)
    }

    /// All it gained, once its agent ended.
    pub fn take_all(&mut self) -> Gained {
        Gained::of(&self.take_turns())
    }

    /// Every turn it holds, which it then forgets.
    fn take_turns(&mut self) -> Vec<Turn> {
        let mut turns = std::mem::take(&mut self.earlier);
        turns.push(std::mem::replace(&mut self.latest, Turn::continued()));
        turns
    }
}

impl Gained {
    fn of(turns: &[Turn]) -> Self {
        let judged = || turns.iter().filter(|turn| !turn.continued);
        Self {
            assistant: judged().any(|turn| turn.gained.assistant),
            usage: judged().any(|turn| turn.gained.usage),
        }
    }
}

/// What a reading makes of what a session gained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub(crate) enum Judged {
    /// It reported usage, or gained no assistant message.
    Metered,
    /// It gained assistant messages but no usage, as after a change of its
    /// tool's session format. `alert` says whether the user hears of it:
    /// the first time for its tool version.
    Unmetered { alert: bool },
}

/// What `gained` says of a session of a tool version that `alerted` says
/// the user was alerted of already, or not.
pub(crate) fn judge(gained: Gained, alerted: bool) -> Judged {
    match gained.assistant && !gained.usage {
        true => Judged::Unmetered { alert: !alerted },
        false => Judged::Metered,
    }
}

/// Judge what `found`'s session gained, and record it as its tool
/// version's drift with the user's alert, the first time for the version.
pub(crate) fn record(tx: &Write<'_>, gained: Gained, found: Drift) -> Result<FollowUps> {
    let alert = match judge(gained, alerted(&tx.state(), &found.tool)) {
        Judged::Metered => return Ok(FollowUps::default()),
        Judged::Unmetered { alert } => alert,
    };
    if alert {
        notifications::insert(tx, &alert_of(&found))?;
        tx.put(&DriftWriter::new(), found.clone());
    }
    Ok(FollowUps {
        user_alerted: alert,
        unmetered: vec![found],
    })
}

/// Whether the user was alerted of a session of `tool` that gained no
/// usage.
fn alerted(state: &State, tool: &Tool) -> bool {
    state.get::<DriftKind>(&key(tool)).is_some()
}

/// The user's alert of `drift`.
fn alert_of(drift: &Drift) -> NewAlert {
    let tool = shown(&drift.tool);
    let message = format!(
        "Session {} of {tool} gained assistant messages but no token usage, so Shoal recorded none for them. {tool} may have changed its session format. Shoal alerts once for each version of the tool.",
        drift.session
    );
    NewAlert::shoal(AlertKind::EnvironmentProblem, About::default(), message)
}

/// `tool` as people name it: its name, with its version where known.
pub(crate) fn shown(tool: &Tool) -> String {
    match &tool.version {
        Some(version) => format!("{} {version}", tool.name),
        None => tool.name.clone(),
    }
}

fn key(tool: &Tool) -> Key {
    Key::of(&[
        tool.name.as_str(),
        tool.version.as_deref().unwrap_or_default(),
    ])
}

#[cfg(test)]
mod tests;
