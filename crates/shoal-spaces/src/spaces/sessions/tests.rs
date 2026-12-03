use super::*;
use crate::execution::recovery::{Record, RecordExt as _, Restorer, Stage};
use crate::time::UnixTime;

fn saved(kind: SavedKind, agent: &str, saved_at: i64) -> SavedEntry {
    let record = Record::new(
        &shoal_protocol::executions::TrackedAgent::named(agent),
        None,
        Stage::Stopped,
        None,
    );
    let execution = ExecutionId::from(format!("{agent}-{saved_at}"));
    let value = match kind {
        SavedKind::Stopped => SavedValue::Stopped(Box::new(record)),
        _ => SavedValue::LastSession(Box::new(record.into_last_session(execution.clone(), None))),
    };
    SavedEntry {
        execution,
        saved_at: UnixTime::from_seconds(saved_at),
        restorer: Restorer::User,
        claimed: false,
        value,
    }
}

fn newest(saved: &[SavedEntry]) -> Option<String> {
    newest_saved_agent(saved).map(|agent| agent.name().to_owned())
}

#[test]
fn a_stopped_agent_names_the_space_before_a_newer_last_session() {
    let saved = [
        saved(SavedKind::Stopped, "claude", 1),
        saved(SavedKind::LastSession, "codex", 2),
    ];
    assert_eq!(newest(&saved).as_deref(), Some("claude"));
}

#[test]
fn the_newest_of_a_kind_names_the_space() {
    let stopped = [
        saved(SavedKind::Stopped, "claude", 2),
        saved(SavedKind::Stopped, "codex", 1),
    ];
    assert_eq!(newest(&stopped).as_deref(), Some("claude"));
    let last = [
        saved(SavedKind::LastSession, "claude", 1),
        saved(SavedKind::LastSession, "codex", 2),
    ];
    assert_eq!(newest(&last).as_deref(), Some("codex"));
    assert_eq!(newest(&[]), None);
}
