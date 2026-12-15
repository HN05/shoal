use super::*;
use shoal_protocol::agent_ends::{EndCause, Load};

fn stopped(cause: Option<EndCause>, idle: bool) -> SavedSession {
    SavedSession {
        id: "execution".into(),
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
    let memory = EndCause::Pressure {
        load: Load::Memory,
        reading: None,
    };
    let label = agent_label(&stopped(Some(memory), false));
    assert!(label.starts_with("claude, stopped "), "{label}");
    assert!(
        label.ends_with(" (critical memory pressure), interrupted"),
        "{label}"
    );
    assert!(!label.contains("execution"), "{label}");
    assert!(agent_label(&stopped(None, true)).ends_with(", idle"));
}

#[test]
fn focus_offers_only_stopped_agents_until_none_remain() {
    let session = |id: &str| SavedSession {
        id: id.into(),
        ..stopped(None, false)
    };
    let mut saved = Saved {
        agents: vec![session("one"), session("two")],
        sessions: vec![session("older"), session("last")],
        ..Saved::default()
    };
    let second = |agents: &[SavedSession], labels: &[String]| {
        assert_eq!(labels.len(), 2, "{labels:?}");
        Ok(agents[1].clone())
    };
    assert_eq!(select(&saved, second).unwrap().id.as_str(), "two");
    saved.agents.clear();
    assert_eq!(select(&saved, second).unwrap().id.as_str(), "last");
    saved.sessions.pop();
    let never = |_: &[SavedSession], _: &[String]| -> Result<_> { panic!("no choice to make") };
    assert_eq!(select(&saved, never).unwrap().id.as_str(), "older");
    saved.sessions.clear();
    select(&saved, never).unwrap_err();
}
