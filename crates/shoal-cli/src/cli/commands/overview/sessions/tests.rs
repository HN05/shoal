use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::*;

const NOW: UnixTime = UnixTime::from_seconds(1_800_000_000);

fn from<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

fn view(sessions: Sessions) -> SessionView {
    SessionView {
        section: Section::Sessions,
        sessions,
        places: Vec::new(),
        terminal_sessions: Vec::new(),
        terminal_sessions_error: None,
        transcripts: Vec::new(),
        transcripts_error: None,
    }
}

fn shown(view: &SessionView) -> Vec<String> {
    lines(view, SpaceNumber::new(7), Palette::stdout(true), NOW)
}

fn field(lines: &[String], label: &str) -> Option<String> {
    (lines.iter()).find_map(|line| line.strip_prefix(label).map(str::to_owned))
}

#[test]
fn the_agent_shows_its_mode_turn_and_whether_its_prompt_cache_expired() {
    let later = NOW + Duration::from_secs(300);
    let sessions = Sessions {
        agent: Some(from(json!("claude"))),
        mode: Some(shoal_protocol::config::modes::ModeName::PLAN),
        turn: Some(shoal_protocol::state::AgentState::Idle),
        prompt_cache_expires_at: Some(later),
        ..Sessions::default()
    };
    let lines = shown(&view(sessions));
    let expires = format!("expires at {}", later.local_minutes());
    assert_eq!(
        lines,
        [
            "agent: claude",
            "mode: plan",
            "state: waiting",
            &format!("prompt cache: {expires}")
        ]
    );

    let earlier = NOW - Duration::from_secs(300);
    let sessions = Sessions {
        prompt_cache_expires_at: Some(earlier),
        ..Sessions::default()
    };
    let expired = format!("expired at {}", earlier.local_minutes());
    assert_eq!(
        field(&shown(&view(sessions)), "prompt cache: "),
        Some(expired)
    );
}

#[test]
fn sleep_shows_how_long_and_when_its_timer_fires() {
    let sleep = |sleep, wake_at| {
        let sessions = Sessions {
            sleep,
            wake_at,
            ..Sessions::default()
        };
        field(&shown(&view(sessions)), "sleep: ")
    };
    assert_eq!(sleep(None, None), None);
    assert_eq!(
        sleep(Some(Sleep::Turn), None).as_deref(),
        Some("until the next turn")
    );
    let timer = NOW + Duration::from_secs(1200);
    let at = timer.local_minutes();
    assert_eq!(
        sleep(None, Some(timer)),
        Some(format!("awake; timer at {at}"))
    );
    assert_eq!(
        sleep(Some(Sleep::Permanent), Some(timer)),
        Some(format!("permanent; timer at {at}"))
    );
    assert_eq!(
        sleep(Some(Sleep::Manual), None).as_deref(),
        Some("manual (shoal sleep s7 --undo)")
    );
}

#[test]
fn an_asleep_agent_shows_how_to_wake_it_and_what_it_keeps() {
    let until = NOW + Duration::from_secs(3600);
    let sessions = Sessions {
        asleep: Some(from(json!({
            "cause": {"kind": "idle_sleep"}, "between_turns": true,
            "keeps": [{"kind": "simulator", "until": until}, {"kind": "containers", "name": "db"}],
        }))),
        ..Sessions::default()
    };
    let lines = shown(&view(sessions));
    let asleep = field(&lines, "asleep: ").unwrap_or_default();
    assert!(
        asleep.contains("an update arrives for it") && asleep.contains("shoal attach s7"),
        "{lines:?}"
    );
    let keeps = field(&lines, "keeps: ").unwrap_or_default();
    let simulator = format!("(until {})", until.local_minutes());
    assert!(
        keeps.contains(&simulator) && keeps.ends_with(" db"),
        "{lines:?}"
    );
}

#[test]
fn a_restart_shows_whether_it_is_in_place_and_its_permission_change() {
    let restart = |restart: Value| {
        let sessions = Sessions {
            restart: Some(from(restart)),
            ..Sessions::default()
        };
        field(&shown(&view(sessions)), "restart: ").unwrap_or_default()
    };
    let waiting = restart(json!({"wait": true}));
    assert!(!waiting.contains(", "), "{waiting}");
    let changed = restart(json!({
        "wait": true, "in_place": true, "change": {"set": {"push": "deny"}, "dropped": ["merge"]},
    }));
    assert!(
        changed.contains(", in place, with ") && changed.contains("push=deny"),
        "{changed}"
    );
}

#[test]
fn a_queued_agent_and_retries_show_what_comes_next() {
    let next = NOW + Duration::from_secs(42);
    let due = NOW + Duration::from_secs(600);
    let sessions = Sessions {
        queued: Some(from(json!({
            "id": "e1", "kind": "launch", "repository_id": "r", "name": "ui",
            "agent": "claude", "issue_title": null, "state": "queued", "position": 3,
            "created_at": 0, "space_id": null,
            "wait": {"state": "held", "held_by": {"reason": "max_heavy_agents"}},
        }))),
        proxy_retry: Some(from(json!({
            "failure": "rate_limited", "attempt": 2, "next_at": next,
        }))),
        turn_retry: Some(from(json!({
            "failure": "overloaded", "attempt": 3, "delivered": false, "due_at": due,
        }))),
        ..Sessions::default()
    };
    let lines = shown(&view(sessions));
    assert_eq!(
        field(&lines, "queued: ").as_deref(),
        Some("queued, position 3, held by machine.max_heavy_agents")
    );
    let api = field(&lines, "API retry: ").unwrap_or_default();
    assert!(
        api.contains("(attempt 2 failed)") && api.ends_with("next attempt in 42s"),
        "{lines:?}"
    );
    let turn = field(&lines, "turn retry: ").unwrap_or_default();
    assert!(
        turn.ends_with(&format!("(attempt 3) at {}", due.local_minutes())),
        "{lines:?}"
    );
}

#[test]
fn terminal_sessions_and_transcripts_list_each_with_why_a_list_failed() {
    let mut shown_view = view(Sessions::default());
    shown_view.terminal_sessions =
        from(json!([{"name": "fix-login", "agent": "claude", "clients": 1}]));
    shown_view.transcripts = from(json!([
        {"agent": "claude", "session": "s-1", "current": true, "path": "/t/s-1.jsonl", "files": []},
        {"agent": "codex", "session": "s-2", "current": false, "error": "unreadable", "files": []},
        {"agent": "codex", "session": "s-3", "current": false, "files": []},
    ]));
    let lines = shown(&shown_view);
    assert!(
        lines[0].starts_with("terminal fix-login  claude"),
        "{lines:?}"
    );
    assert_eq!(
        lines[1..],
        [
            "claude  s-1  current  /t/s-1.jsonl",
            "codex  s-2  unreadable",
            "codex  s-3  no transcript on this machine",
        ]
    );

    let mut failed = view(Sessions::default());
    failed.terminal_sessions_error = Some("no terminal host".into());
    failed.transcripts_error = Some("daemon refused".into());
    assert_eq!(shown(&failed), ["no terminal host", "daemon refused"]);
}

#[test]
fn a_space_without_an_agent_or_sessions_says_so() {
    assert_eq!(shown(&view(Sessions::default())), ["No sessions."]);
}
