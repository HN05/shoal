//! Hook groups agents run Shoal through, in the event-and-group shape Claude
//! Code and Codex share. Integrations choose the events and how the agent
//! receives them.
use serde_json::{Map, Value, json};

use crate::state::AgentState;

/// Agent hook events that receive undelivered agent messages as context:
/// after each tool call, and when the user submits a prompt.
pub(crate) const MESSAGE_EVENTS: [&str; 2] = ["PostToolUse", "UserPromptSubmit"];

const MESSAGE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// How long a message hook waits for the daemon, leaving the rest of
/// [`MESSAGE_TIMEOUT`] to start and print.
pub const MESSAGE_DAEMON_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The session start sources that leave an agent waiting for its first turn:
/// a restart to compact the context happens mid-turn.
pub(crate) const SESSION_START: &str = "startup|resume|clear";

/// This Shoal executable quoted for hook shell text. The hooks inherit the
/// execution's scope and state directory.
pub(crate) fn shoal() -> std::io::Result<String> {
    let shoal = executable(crate::installed::started())?;
    Ok(crate::shell::quote(&[&shoal.to_string_lossy()]))
}

/// The path hooks run Shoal through: the one the process that launches the
/// agent started through, as `started` read it, even after an upgrade
/// replaced the binary there. The daemon restarts into the installed
/// release, so hooks that named the binary this process runs, as for an
/// agent restored in place before its wrapper could continue from the
/// installed release, would speak a protocol the daemon refuses.
fn executable(started: &crate::installed::Executable) -> std::io::Result<std::path::PathBuf> {
    match started.path() {
        Some(path) => Ok(path.to_owned()),
        None => crate::process::executable::invoked_executable(),
    }
}

/// The groups that deliver messages to an agent with `integration`, which
/// tells the prompts the agent tool queued itself from the user's.
pub(crate) fn messages(
    shoal: &str,
    integration: crate::ai::IntegrationKind,
) -> impl Iterator<Item = (&'static str, Value)> {
    let handler = json!({
        "type": "command",
        "command": format!(
            "{shoal} internal deliver --integration {}",
            crate::shell::quote(&[integration.as_str()])
        ),
        "timeout": MESSAGE_TIMEOUT.as_secs(),
    });
    MESSAGE_EVENTS
        .into_iter()
        .map(move |event| (event, json!({"hooks": [handler.clone()]})))
}

/// The group that tells a subagent, as it starts, which workspace it works
/// in: it inherits the agent's scope, and under Codex its instructions too.
pub(crate) fn subagent(shoal: &str) -> (&'static str, Value) {
    let group = json!({"hooks": [{
        "type": "command",
        "command": format!("{shoal} internal subagent-start"),
        "timeout": 10,
    }]});
    ("SubagentStart", group)
}

/// The groups that report the subagents an agent with `integration` starts
/// and stops, and the session start that ends those of the session before,
/// which the daemon counts as work while the agent idles. They never fail,
/// as [`state`] does not.
pub(crate) fn subagent_reports(
    shoal: &str,
    integration: crate::ai::IntegrationKind,
) -> [(&'static str, Value); 3] {
    let group = |matcher: Option<&str>| {
        let mut group = json!({ "hooks": [{
            "type": "command",
            "command": format!(
                "{shoal} internal subagent --integration {} >/dev/null 2>&1 || true",
                crate::shell::quote(&[integration.as_str()])
            ),
            "timeout": 10,
        }] });
        if let Some(matcher) = matcher {
            group["matcher"] = matcher.into();
        }
        group
    };
    [
        ("SessionStart", group(Some(SESSION_START))),
        ("SubagentStart", group(None)),
        ("SubagentStop", group(None)),
    ]
}

/// The change to the running subagents that `event` reports, in the shape
/// Claude Code's and Codex's hook events share: a subagent's start or stop
/// names its `agent_id`.
pub(crate) fn subagent_change(event: &Value) -> Option<crate::protocol::SubagentChange> {
    use crate::protocol::SubagentChange;
    let agent_id = || event["agent_id"].as_str().map(str::to_owned);
    match event["hook_event_name"].as_str()? {
        "SessionStart" => Some(SubagentChange::SessionStarted),
        "SubagentStart" => Some(SubagentChange::Started {
            agent_id: agent_id()?,
        }),
        "SubagentStop" => Some(SubagentChange::Stopped {
            agent_id: agent_id()?,
        }),
        _ => None,
    }
}

pub(crate) fn session_start(shoal: &str) -> (&'static str, Value) {
    (
        "SessionStart",
        state(shoal, Some(SESSION_START), AgentState::Idle),
    )
}

pub(crate) fn state(shoal: &str, matcher: Option<&str>, state: AgentState) -> Value {
    let mut group = json!({ "hooks": [{
        "type": "command",
        "command": report(shoal, state),
        "timeout": 10,
    }] });
    if let Some(matcher) = matcher {
        group["matcher"] = matcher.into();
    }
    group
}

/// Shell text reporting `state` that never fails, so a stopped daemon cannot
/// block or interrupt the agent's turn.
fn report(shoal: &str, state: AgentState) -> String {
    format!("{shoal} internal agent-state {state} >/dev/null 2>&1 || true")
}

/// The group that reports the end of a turn of an agent with `integration`,
/// which reads how long the agent's prompt cache lives from the environment
/// the hook runs in. It never fails, as [`state`] does not.
pub(crate) fn turn_ended(shoal: &str, integration: crate::ai::IntegrationKind) -> Value {
    json!({ "hooks": [{
        "type": "command",
        "command": format!(
            "{shoal} internal agent-state idle --ends-turn {} >/dev/null 2>&1 || true",
            crate::shell::quote(&[integration.as_str()])
        ),
        "timeout": 10,
    }] })
}

/// The group that reports a turn an API error ended for an agent with
/// `integration`, which reads the failure from the hook's event; the turn
/// leaves the agent idle. It never fails, as [`state`] does not.
pub(crate) fn turn_failed(shoal: &str, integration: crate::ai::IntegrationKind) -> Value {
    json!({ "hooks": [{
        "type": "command",
        "command": format!(
            "{shoal} internal turn-failed --integration {} >/dev/null 2>&1 || true",
            crate::shell::quote(&[integration.as_str()])
        ),
        "timeout": 10,
    }] })
}

/// The group that reports a turn an interrupt ended for an agent with
/// `integration`, which leaves the agent idle. It never fails, as [`state`]
/// does not.
pub(crate) fn turn_interrupted(shoal: &str, integration: crate::ai::IntegrationKind) -> Value {
    json!({ "hooks": [{
        "type": "command",
        "command": format!(
            "{shoal} internal turn-interrupted --integration {} >/dev/null 2>&1 || true",
            crate::shell::quote(&[integration.as_str()])
        ),
        "timeout": 10,
    }] })
}

/// The group that reports the plan an agent with `integration` keeps in
/// the plan tools `matcher` names, after each call of one. It never fails,
/// as [`state`] does not.
pub(crate) fn plan(
    shoal: &str,
    integration: crate::ai::IntegrationKind,
    matcher: &str,
) -> (&'static str, Value) {
    let group = json!({
        "matcher": matcher,
        "hooks": [{
            "type": "command",
            "command": format!(
                "{shoal} internal plan --integration {} >/dev/null 2>&1 || true",
                crate::shell::quote(&[integration.as_str()])
            ),
            "timeout": 10,
        }],
    });
    ("PostToolUse", group)
}

/// The group that reports what a tool call `matcher` selects of an agent
/// with `integration` changes, before or after it, and prints what Shoal
/// asks about the edits after one. It never fails, as [`state`] does
/// not, and never blocks the call.
pub(crate) fn edits(
    shoal: &str,
    integration: crate::ai::IntegrationKind,
    matcher: Option<&str>,
) -> Value {
    let mut group = json!({ "hooks": [{
        "type": "command",
        "command": format!(
            "{shoal} internal edit --integration {} 2>/dev/null || true",
            crate::shell::quote(&[integration.as_str()])
        ),
        "timeout": EDIT_TIMEOUT.as_secs(),
    }] });
    if let Some(matcher) = matcher {
        group["matcher"] = matcher.into();
    }
    group
}

/// The group that refuses a write in the checkout of a space without a
/// worktree. A check that fails lets the tool run.
pub(crate) fn checkout_writes(
    shoal: &str,
    integration: crate::ai::IntegrationKind,
    matcher: &str,
) -> (&'static str, Value) {
    let command = format!(
        "{shoal} internal check-writes --integration {} 2>/dev/null || true",
        crate::shell::quote(&[integration.as_str()])
    );
    let group = json!({
        "matcher": matcher,
        "hooks": [{"type": "command", "command": command, "timeout": 10}],
    });
    ("PreToolUse", group)
}

/// What a `PreToolUse` hook prints to refuse its call.
pub fn refusal(reason: &str) -> Value {
    json!({"hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "deny",
        "permissionDecisionReason": reason,
    }})
}

/// A path a tool's input names, from the directory its hook event gives.
pub(crate) fn absolute(event: &Value, path: &str) -> std::path::PathBuf {
    std::path::Path::new(event["cwd"].as_str().unwrap_or_default()).join(path)
}

/// How long an edit hook may take: it snapshots the worktree.
const EDIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

pub(crate) fn by_event(
    groups: impl IntoIterator<Item = (&'static str, Value)>,
) -> Map<String, Value> {
    let mut hooks = Map::new();
    for (event, group) in groups {
        if let Value::Array(groups) = hooks.entry(event).or_insert_with(|| json!([])) {
            groups.push(group);
        }
    }
    hooks
}

#[cfg(test)]
mod tests;
