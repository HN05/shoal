use super::*;
use crate::forge::updates::{Update, UpdateKind};
use crate::time::UnixTime;
use shoal_protocol::alerts::Alert;

#[test]
fn attached_files_follow_the_message_text() {
    let message = |text: &str| Alert {
        message: text.into(),
        files: vec![shoal_protocol::files::SentFile {
            id: 3,
            space: "w".into(),
            name: "shot.png".into(),
            title: None,
            copy: shoal_protocol::files::KeptCopy::Here {
                path: "/repo/.attachments/w/k/0/shot.png".into(),
            },
        }],
        ..alert("")
    };
    let updates = Updates {
        updates: Vec::new(),
        alerts: vec![message("See the crash"), message("")],
        leftovers: Vec::new(),
        own_memory_rise: None,
        timed_out: false,
        superseded: false,
    };
    let context = Inbox {
        space: "worker".into(),
        kind: "workspace",
    }
    .hook_context(&updates);
    let entries: Vec<_> = context.lines().skip(1).collect();
    assert_eq!(entries.len(), 3, "{context}");
    assert!(entries[0].ends_with("See the crash"), "{context}");
    for entry in &entries[1..] {
        assert!(
            entry.ends_with("/repo/.attachments/w/k/0/shot.png"),
            "{context}"
        );
    }
}

#[test]
fn hook_context_lists_alerts_and_item_activity() {
    let updates = Updates {
        updates: vec![Update {
            url: "https://forge.example/team/repo/pulls/7".into(),
            kind: UpdateKind::Comment,
            message: "Comments or reviews changed".into(),
            delivery: "one".into(),
            check: None,
            workspace: None,
        }],
        alerts: vec![alert("Stop the dev server")],
        leftovers: Vec::new(),
        own_memory_rise: None,
        timed_out: false,
        superseded: false,
    };
    let context = Inbox {
        space: "worker".into(),
        kind: "workspace",
    }
    .hook_context(&updates);
    for part in [
        "- message from the user: Stop the dev server\n",
        "- https://forge.example/team/repo/pulls/7 [comment]: Comments or reviews changed",
    ] {
        assert!(context.contains(part), "{part:?} in {context}");
    }
}

#[test]
fn only_a_subagent_call_is_left_undelivered() {
    assert!(from_subagent(
        r#"{"hook_event_name":"PostToolUse","agent_id":"a1","agent_type":"general-purpose"}"#
    ));
    // A session started with `--agent` names its type, not a subagent.
    assert!(!from_subagent(
        r#"{"hook_event_name":"PostToolUse","agent_type":"reviewer"}"#
    ));
    assert!(!from_subagent(r#"{"hook_event_name":"PostToolUse"}"#));
    assert!(!from_subagent(""));
}

#[test]
fn only_prompts_the_user_submits_reply_in_the_chat() {
    let prompt = |text: &str| submitted(text, IntegrationKind::Claude);
    assert_eq!(prompt("Use SQLite.").as_deref(), Some("Use SQLite."));
    let wake = inbox()
        .wake_prompt(&with_alerts(vec![alert("Rebase")]))
        .unwrap();
    assert!(prompt(&wake).is_none());
    // A wake typed after a draft the user left in the input.
    assert!(prompt(&format!("half a thought{wake}\n")).is_none());
    let tool_call = r#"{"hook_event_name":"PostToolUse","tool_name":"Bash"}"#;
    assert!(user_prompt(tool_call, IntegrationKind::Claude).is_none());
    assert!(user_prompt("", IntegrationKind::Claude).is_none());
}

#[test]
fn a_prompt_the_agent_tool_queued_itself_is_no_reply() {
    let queued = "<task-notification>\n<summary>Stop hook feedback</summary>\n</task-notification>";
    assert!(submitted(queued, IntegrationKind::Claude).is_none());
}

fn submitted(text: &str, integration: IntegrationKind) -> Option<String> {
    let input = serde_json::json!({"hook_event_name": "UserPromptSubmit", "prompt": text});
    user_prompt(&input.to_string(), integration)
}

#[test]
fn only_a_submitted_prompt_starts_the_turn_its_delivery_reports() {
    assert!(starts_turn(
        r#"{"hook_event_name":"UserPromptSubmit","prompt":"Go"}"#
    ));
    assert!(!starts_turn(
        r#"{"hook_event_name":"PostToolUse","tool_name":"Bash"}"#
    ));
    assert!(!starts_turn(""));
}

fn alert(text: &str) -> Alert {
    Alert {
        id: 1,
        seq: 1,
        created_at: UnixTime::from_seconds(0),
        kind: shoal_protocol::alerts::AlertKind::Message,
        sender: shoal_protocol::alerts::Sender::User,
        recipient: None,
        space: None,
        space_id: None,
        number: None,
        message: text.into(),
        references: Vec::new(),
        read: false,
        files: Vec::new(),
        machine: None,
    }
}

#[test]
fn hook_context_tells_an_agent_that_built_directly_how_far_its_memory_rose() {
    let updates = Updates {
        updates: Vec::new(),
        alerts: Vec::new(),
        leftovers: Vec::new(),
        own_memory_rise: Some(ByteCount(3 << 30)),
        timed_out: false,
        superseded: false,
    };
    let inbox = Inbox {
        space: "worker".into(),
        kind: "workspace",
    };
    let context = inbox.hook_context(&updates);
    assert!(context.contains("3.0 GiB more memory"), "{context}");
    assert!(context.contains("`shoal run <name>`"), "{context}");
}

fn inbox() -> Inbox {
    Inbox {
        space: "talk".into(),
        kind: "chat",
    }
}

fn with_alerts(alerts: Vec<Alert>) -> Updates {
    Updates {
        updates: Vec::new(),
        alerts,
        leftovers: Vec::new(),
        own_memory_rise: None,
        timed_out: false,
        superseded: false,
    }
}

#[test]
fn a_wake_prompt_carries_each_alert_s_kind_sender_and_text() {
    let moved = Alert {
        kind: shoal_protocol::alerts::AlertKind::SpaceMoved,
        sender: shoal_protocol::alerts::Sender::Shoal,
        ..alert("Your space moved here from machine shoal.")
    };
    let prompt = inbox().wake_prompt(&with_alerts(vec![moved])).unwrap();
    assert!(
        prompt.contains("- space_moved from Shoal: Your space moved here from machine shoal."),
        "{prompt}"
    );
    assert!(inbox().wake_prompt(&with_alerts(Vec::new())).is_none());
}

#[test]
fn a_wake_prompt_types_no_keys_from_alert_text() {
    let prompt = inbox()
        .wake_prompt(&with_alerts(vec![alert("done\x1b[201~\r")]))
        .unwrap();
    assert!(!prompt.contains(['\x1b', '\r']), "{prompt:?}");
}

#[test]
fn a_wake_prompt_leaves_entries_past_its_size_to_the_hook() {
    let long = "x".repeat(WAKE_PROMPT_BYTES);
    let updates = with_alerts(vec![alert("First"), alert(&long), alert("Third")]);
    let prompt = inbox().wake_prompt(&updates).unwrap();
    assert!(prompt.len() < WAKE_PROMPT_BYTES * 2, "{}", prompt.len());
    assert!(
        prompt.ends_with("\n1 more update follows in this prompt's hook context."),
        "{prompt}"
    );
    let left = uncarried(&updates, &prompt);
    let left: Vec<_> = left.alerts.iter().map(|alert| &alert.message).collect();
    assert_eq!(left, [&long]);
}

#[test]
fn the_hook_of_a_wake_prompt_delivers_only_what_the_prompt_lacks() {
    let carried = with_alerts(vec![alert("Rebase\r\nnow")]);
    let prompt = inbox().wake_prompt(&carried).unwrap();
    let input = serde_json::json!({"hook_event_name": "UserPromptSubmit", "prompt": prompt});
    let prompt = wake_prompt(&input.to_string()).unwrap();
    let mut updates = with_alerts(vec![alert("Rebase\r\nnow"), alert("CI passed")]);
    updates.updates.push(Update {
        url: "https://forge.example/team/repo/pulls/7".into(),
        kind: UpdateKind::Comment,
        message: "Comments or reviews changed".into(),
        delivery: "one".into(),
        check: None,
        workspace: None,
    });
    let left = uncarried(&updates, &prompt);
    let alerts: Vec<_> = left.alerts.iter().map(|alert| &alert.message).collect();
    assert_eq!(alerts, ["CI passed"]);
    assert_eq!(left.updates.len(), 1);
    assert!(wake_prompt(r#"{"hook_event_name":"UserPromptSubmit","prompt":"Go"}"#).is_none());
}

#[test]
fn an_alert_that_begins_a_carried_one_is_not_carried() {
    let prompt = inbox()
        .wake_prompt(&with_alerts(vec![alert("Stop the dev server")]))
        .unwrap();
    let updates = with_alerts(vec![alert("Stop the dev server"), alert("Stop")]);
    let left = uncarried(&updates, &prompt);
    let left: Vec<_> = left.alerts.iter().map(|alert| &alert.message).collect();
    assert_eq!(left, ["Stop"]);
}

#[test]
fn a_wake_prompt_carries_the_memory_rise_its_read_told() {
    let mut updates = with_alerts(vec![alert("Rebase")]);
    updates.own_memory_rise = Some(ByteCount(3 << 30));
    let prompt = inbox().wake_prompt(&updates).unwrap();
    assert!(prompt.contains("3.0 GiB more memory"), "{prompt}");
}

#[test]
fn an_opening_prompt_carries_the_alerts_without_item_activity() {
    let updates = Updates {
        updates: vec![Update {
            url: "https://forge.example/team/repo/pulls/7".into(),
            kind: UpdateKind::Comment,
            message: "Comments or reviews changed".into(),
            delivery: "one".into(),
            check: None,
            workspace: None,
        }],
        ..with_alerts(vec![alert("Rebase onto main")])
    };
    let prompt = inbox().opening_prompt(&updates).unwrap();
    assert!(prompt.contains("Rebase onto main"), "{prompt}");
    assert!(!prompt.contains("pulls/7"), "{prompt}");
    let activity_only = Updates {
        alerts: Vec::new(),
        ..updates
    };
    assert!(inbox().opening_prompt(&activity_only).is_none());
}
