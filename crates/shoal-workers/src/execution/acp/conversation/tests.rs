use shoal_acp::{Handler as _, PermissionKind, PermissionOption};

use super::*;

type Received = tokio::sync::mpsc::UnboundedReceiver<(Report, std::time::SystemTime)>;

fn conversation(file: &Path) -> (Conversation, Received) {
    let (reports, received) = Reports::to_test();
    (Conversation::new(file, reports), received)
}

#[tokio::test]
async fn each_message_is_a_line_of_the_session_file() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("opencode-1.jsonl");
    let (conversation, _) = conversation(&file);
    conversation.record("session/prompt", serde_json::json!({"prompt": []}));
    conversation.record("session/update", serde_json::json!({"update": {}}));
    let text = std::fs::read_to_string(&file).unwrap();
    let methods: Vec<String> = (text.lines())
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .map(|line| line["method"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(methods, ["session/prompt", "session/update"], "{text}");
}

#[tokio::test]
async fn the_agent_waits_while_its_permission_request_does() {
    let directory = tempfile::tempdir().unwrap();
    let (conversation, mut reports) = conversation(&directory.path().join("a.jsonl"));
    let request = Permission {
        title: None,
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
    let (conversation, _) = conversation(&directory.path().join("a.jsonl"));
    conversation.update(Update::AgentMessage("Fixed ".into()));
    conversation.update(Update::AgentMessage("it.".into()));
    assert_eq!(conversation.take_message(), "Fixed it.");
    assert_eq!(conversation.take_message(), "");
}
