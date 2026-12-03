//! The causes of agents' stops that releases before typed causes recorded
//! as text, as the JSON of the cause that names each, which the migrations
//! of every schema write in the text's place. Text no release wrote becomes
//! the unknown cause.
use serde_json::{Value, json};

/// Each text a release wrote for a cause with nothing to say, with that
/// cause's kind.
const KINDS: &[(&str, &str)] = &[
    ("idle while the user is away", "idle_sleep"),
    ("making room for queued work", "making_room"),
    ("its space is blocked", "blocked"),
    ("its rate or usage limit is reached", "rate_limited"),
    ("its last turn failed with an API error", "turn_retry"),
    ("restarted by shoal restart", "restart"),
    ("stopped by shoal stop", "user_stop"),
    (
        "its restore was cancelled with shoal queue cancel",
        "restore_cancelled",
    ),
    ("its space moves to another machine", "moving"),
    ("another machine took its space over", "taken_over"),
    ("stopped to repair the workspace", "repair"),
    ("its chat became a workspace", "conversion"),
    ("another agent tool takes its space's work over", "handoff"),
    ("the workspace is being removed", "removal"),
    ("the system is shutting down", "shutdown"),
    ("the Shoal daemon is stopping", "daemon_stop"),
    ("the Shoal daemon shut down", "daemon_stop"),
    ("the Shoal daemon stopped", "daemon_stop"),
    ("the user walked away from this machine", "walked_away"),
    ("this machine is going to sleep", "machine_sleep"),
    ("the user paused this machine", "machine_pause"),
    ("its machine went down", "machine_down"),
    ("the OOM killer ended it", "oom_kill"),
];

/// What a restore waited for when it waited for an update or a turn retry,
/// as releases wrote it: such a restore's agent stopped between turns.
const BETWEEN_TURNS: &[&str] = &[
    "an update arrives for it",
    "nothing blocks its space",
    "the limit resets and Shoal retries its turn",
    "Shoal retries its turn",
];

/// The cause the stop `reason` names, as JSON, with `wakes`, what its
/// restore waited for, where its record kept that.
pub fn cause(reason: &str, wakes: Option<&str>) -> Value {
    if let Some(stopped) = reason.strip_suffix("; its stop could not be recorded") {
        return json!({"kind": "unrecorded", "cause": cause(stopped, wakes)});
    }
    if let Some(disk) = disk_space(reason, wakes) {
        return disk;
    }
    let signal = |signal, reached| json!({"kind": "signal", "signal": signal, "reached": reached});
    match reason {
        "critical memory pressure" => json!({"kind": "pressure", "load": "memory"}),
        "sustained CPU overload" => json!({"kind": "pressure", "load": "cpu"}),
        "its terminal closed" => signal("SIGHUP", "wrapper"),
        "its session was terminated" => signal("SIGTERM", "wrapper"),
        "it was killed" => signal("SIGKILL", "agent"),
        reason => {
            let kind = (KINDS.iter())
                .find(|(text, _)| *text == reason)
                .map_or("unknown", |(_, kind)| kind);
            json!({"kind": kind})
        }
    }
}

/// Whether a restore that waited for `wakes`, as its record kept it,
/// restores an agent stopped between turns.
pub fn between_turns(wakes: &str) -> bool {
    BETWEEN_TURNS.contains(&wakes)
}

/// The disk space cause `reason` names, with what its restore waited for
/// in `wakes`; none for another reason. Without `wakes`, the agent restores
/// once free space is back above the threshold that stopped it.
fn disk_space(reason: &str, wakes: Option<&str>) -> Option<Value> {
    let rest = reason.strip_prefix("free disk space is below ")?;
    let (stop_gib, rest) = rest.split_once(" GiB at ")?;
    let rest = rest.strip_suffix(" GiB free); all running agents stopped")?;
    let (path, free) = rest.rsplit_once(" (")?;
    let stop_gib: u64 = stop_gib.parse().ok()?;
    let free: f64 = free.parse().ok()?;
    let resume_gib = (wakes)
        .and_then(|wakes| {
            wakes
                .strip_prefix("free disk space reaches ")?
                .strip_suffix(" GiB")
        })
        .and_then(|gib| gib.parse::<u64>().ok())
        .unwrap_or(stop_gib);
    Some(json!({
        "kind": "disk_space",
        "path": path,
        "free_bytes": (free * f64::from(1 << 30)) as u64,
        "stop_gib": stop_gib,
        "resume_gib": resume_gib,
    }))
}

#[cfg(test)]
mod tests;
