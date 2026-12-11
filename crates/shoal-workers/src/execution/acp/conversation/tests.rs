use shoal_acp::{Handler as _, PermissionKind, PermissionOption};

use shoal_protocol::tool_calls::ToolCallVerdict;

use super::{super::asks::stand_in::Scripted, *};

type Received = tokio::sync::mpsc::UnboundedReceiver<(Report, std::time::SystemTime)>;

fn conversation(file: &Path) -> (Conversation, Received) {
    let (reports, received) = Reports::to_test();
    let (asks, _) = Scripted::new();
    let asks = asks.with_verdicts([ToolCallVerdict::Allow]);
    let (interrupts, unsettled) = (Interrupts::new(), Unsettled::new());
    let conversation = Conversation::new(file, reports, Arc::new(asks), interrupts, unsettled);
    (conversation, received)
}

#[tokio::test]
async fn each_message_is_a_line_of_the_sessions_file() {
    let directory = tempfile::tempdir().unwrap();
    let (conversation, _) = conversation(directory.path());
    conversation.open_file(Some("ses_1"));
    let prompt = serde_json::json!({"prompt": []});
    conversation.record("session/prompt", Message::Params(prompt));
    let answer = serde_json::json!({"stopReason": "end_turn"});
    conversation.record("session/prompt", Message::Result(answer));
    let text = std::fs::read_to_string(directory.path().join("ses_1.jsonl")).unwrap();
    let parts: Vec<String> = (text.lines())
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .map(|line| {
            let part = ["params", "result"]
                .into_iter()
                .find(|key| line.get(key).is_some());
            format!(
                "{} {}",
                line["method"].as_str().unwrap_or_default(),
                part.unwrap_or_default()
            )
        })
        .collect();
    assert_eq!(
        parts,
        ["session/prompt params", "session/prompt result"],
        "{text}"
    );
}

#[tokio::test]
async fn the_agent_waits_while_its_permission_request_does() {
    let directory = tempfile::tempdir().unwrap();
    let (conversation, mut reports) = conversation(directory.path());
    let request = Permission {
        session_id: "s1".into(),
        tool_call_id: "call-1".into(),
        title: None,
        kind: None,
        input: None,
        options: vec![PermissionOption {
            id: "once".into(),
            kind: Some(PermissionKind::AllowOnce),
        }],
    };
    let answer = conversation.permission(request).await;
    assert_eq!(answer, PermissionAnswer::Selected("once".into()));
    let mut states = Vec::new();
    for _ in 0..2 {
        states.push(reports.recv().await.map(|(report, _)| report));
    }
    assert_eq!(
        states,
        [
            Some(Report::State(AgentState::Waiting)),
            Some(Report::State(AgentState::Working))
        ]
    );
}

#[tokio::test]
async fn the_turns_message_gathers_its_text() {
    let directory = tempfile::tempdir().unwrap();
    let (conversation, _) = conversation(directory.path());
    conversation.update(Update::AgentMessage("Fixed ".into()));
    conversation.update(Update::AgentMessage("it.".into()));
    assert_eq!(conversation.take_message(), "Fixed it.");
    assert_eq!(conversation.take_message(), "");
}

#[tokio::test(start_paused = true)]
async fn the_agent_waits_until_its_last_request_is_answered() {
    let directory = tempfile::tempdir().unwrap();
    let (reports, mut received) = Reports::to_test();
    let (asks, _) = Scripted::new();
    let second = std::time::Duration::from_secs(1);
    let asks = (asks.with_late_verdict(second, ToolCallVerdict::Allow))
        .with_late_verdict(second * 2, ToolCallVerdict::Allow);
    let (interrupts, unsettled) = (Interrupts::new(), Unsettled::new());
    let conversation = Conversation::new(
        directory.path(),
        reports,
        Arc::new(asks),
        interrupts,
        unsettled,
    );
    let request = |id: &str| Permission {
        session_id: "s1".into(),
        tool_call_id: id.into(),
        title: None,
        kind: None,
        input: None,
        options: vec![PermissionOption {
            id: "once".into(),
            kind: Some(PermissionKind::AllowOnce),
        }],
    };
    let first = conversation.permission(request("call-1"));
    let later = conversation.permission(request("call-2"));
    first.await;
    let mut states = Vec::new();
    while let Ok((report, _)) = received.try_recv() {
        states.push(report);
    }
    assert_eq!(
        states,
        [
            Report::State(AgentState::Waiting),
            Report::State(AgentState::Waiting)
        ]
    );
    later.await;
    let working = received.recv().await.map(|(report, _)| report);
    assert_eq!(working, Some(Report::State(AgentState::Working)));
}
