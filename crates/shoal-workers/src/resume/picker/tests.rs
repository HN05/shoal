use super::*;
use shoal_protocol::agent_ends::{EndCause, Load};

fn stopped(cause: Option<EndCause>, idle: bool) -> SavedSession {
    SavedSession {
        id: "execution".into(),
        path: "execution.recovery.json".into(),
        agent: Some("claude".into()),
        stopped_at: Some(crate::time::UnixTime::now()),
        cause,
        idle,
        waits_in_wrapper: false,
        origin: None,
    }
}

#[test]
fn agents_are_labelled_by_name_stop_time_and_reason() {
    let memory = EndCause::Pressure { load: Load::Memory };
    let label = agent_label(&stopped(Some(memory), false));
    assert!(label.starts_with("claude, stopped "), "{label}");
    assert!(
        label.ends_with(" (critical memory pressure), interrupted"),
        "{label}"
    );
    assert!(!label.contains("execution"), "{label}");
    assert!(agent_label(&stopped(None, true)).ends_with(", idle"));
}
