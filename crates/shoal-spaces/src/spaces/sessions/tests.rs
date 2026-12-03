use super::*;
use crate::time::UnixTime;

fn saved(kind: SavedKind, agent: Option<&str>, stopped_at: i64) -> SavedFile {
    SavedFile {
        execution: format!("{kind}-{stopped_at}").into(),
        kind,
        agent: agent.map(Agent::from),
        stopped_at: Some(UnixTime::from_seconds(stopped_at)),
        cause: None,
    }
}

fn newest(listed: &[SavedFile]) -> Option<String> {
    newest_saved_agent(listed).map(|agent| agent.name().to_owned())
}

#[test]
fn a_stopped_agent_names_the_space_before_a_newer_last_session() {
    let listed = [
        saved(SavedKind::Stopped, Some("claude"), 1),
        saved(SavedKind::LastSession, Some("codex"), 2),
    ];
    assert_eq!(newest(&listed).as_deref(), Some("claude"));
}

#[test]
fn the_newest_of_a_kind_names_the_space() {
    let stopped = [
        saved(SavedKind::Stopped, Some("claude"), 2),
        saved(SavedKind::Stopped, Some("codex"), 1),
    ];
    assert_eq!(newest(&stopped).as_deref(), Some("claude"));
    let last = [
        saved(SavedKind::LastSession, Some("claude"), 1),
        saved(SavedKind::LastSession, Some("codex"), 2),
    ];
    assert_eq!(newest(&last).as_deref(), Some("codex"));
}

#[test]
fn a_newest_file_that_cannot_be_read_names_no_agent() {
    let listed = [
        saved(SavedKind::Stopped, Some("claude"), 1),
        saved(SavedKind::Stopped, None, 2),
    ];
    assert_eq!(newest(&listed), None);
    assert_eq!(newest(&[]), None);
}
