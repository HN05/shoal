use super::*;
use crate::test_support::{Server, agent_on, repo_on};
use shoal_forge_types::backends::ForgeKind;

#[tokio::test]
async fn repeated_reads_send_the_validators_and_keep_the_unchanged_body() {
    let server = Server::start(|request| match request.header("If-None-Match") {
        Some("\"v1\"") => (304, Vec::new(), Vec::new()),
        _ => (200, vec!["ETag: \"v1\"".into()], r#"{"number":7}"#.into()),
    });
    let memory = crate::transport::memory::Memory::default();
    let account = || agent_on(&server, "agent").remembering(memory.clone());
    let repo = repo_on(&server, ForgeKind::GitHub, "team/project");
    let read = Request::get("repos/team/project/issues/7".into());
    for _ in 0..2 {
        let body = repo.send(&account(), &read).await.unwrap();
        assert_eq!(body, serde_json::json!({"number": 7}));
    }
    let received = server.received();
    assert_eq!(received.len(), 2, "{received:?}");
    assert_eq!(received[0].line, "GET /api/v3/repos/team/project/issues/7");
    assert_eq!(received[0].header("Authorization"), Some("Bearer agent"));
    assert_eq!(received[0].header("If-None-Match"), None);
    assert_eq!(received[1].header("If-None-Match"), Some("\"v1\""));
    let edit = Request::new(HttpMethod::Patch, read.endpoint.clone(), None);
    repo.send(&account(), &edit).await.unwrap();
    repo.send(&agent_on(&server, "agent"), &read).await.unwrap();
    let received = server.received();
    assert!(
        received[2..]
            .iter()
            .all(|request| request.header("If-None-Match").is_none()),
        "{received:?}"
    );
}

#[tokio::test]
async fn reads_are_sent_again_after_a_failure_that_may_pass_and_changes_are_not() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let sent = AtomicUsize::new(0);
    let server = Server::start(move |_| match sent.fetch_add(1, Ordering::SeqCst) % 2 {
        0 => (500, Vec::new(), Vec::new()),
        _ => (200, Vec::new(), r#"{"number":7}"#.into()),
    });
    let account = agent_on(&server, "agent");
    let repo = repo_on(&server, ForgeKind::GitHub, "team/project");
    let endpoint = "repos/team/project/issues/7".to_owned();
    let read = repo.send(&account, &Request::get(endpoint.clone())).await;
    assert_eq!(read.unwrap(), serde_json::json!({"number": 7}));
    let edit = Request::new(HttpMethod::Patch, endpoint, None);
    assert!(repo.send(&account, &edit).await.is_err());
    assert_eq!(server.received().len(), 3);
}

#[test]
fn failed_responses_report_status_and_messages() {
    assert_eq!(http_body(201, "{\"number\":7}").unwrap(), "{\"number\":7}");
    let error = http_body(404, "{\"message\":\"user does not exist\"}").unwrap_err();
    assert_eq!(format!("{error:#}"), "HTTP 404: user does not exist");
    let error = http_body(502, "<html>busy</html>").unwrap_err();
    assert_eq!(format!("{error:#}"), "HTTP 502: <html>busy</html>");
    assert!(error.downcast_ref::<Transient>().is_some());
    assert_eq!(format!("{:#}", http_body(404, "").unwrap_err()), "HTTP 404");
}

#[test]
fn encoding_keeps_unreserved_characters() {
    assert_eq!(encode("feat/a b#1", true), "feat/a%20b%231");
    assert_eq!(encode("feat/ü", false), "feat%2F%C3%BC");
}

#[test]
fn github_errors_name_each_validation_failure() {
    let body = r#"{"message":"Validation Failed","errors":[{"message":"A pull request already exists"},"base invalid"]}"#;
    assert_eq!(
        error_message(body).unwrap(),
        "Validation Failed: A pull request already exists; base invalid"
    );
    assert_eq!(error_message("not json"), None);
    let gitlab = r#"{"message":{"title":["can't be blank","is too short"],"base":"bad"}}"#;
    let message = error_message(gitlab).unwrap();
    let mut fields: Vec<_> = message.split("; ").collect();
    fields.sort_unstable();
    assert_eq!(
        fields,
        ["base: \"bad\"", "title can't be blank, is too short"]
    );
    assert_eq!(
        error_message(r#"{"error":"insufficient_scope"}"#).unwrap(),
        "insufficient_scope"
    );
    assert_eq!(
        error_message(r#"{"type":"error","error":{"message":"Repository not found"}}"#).unwrap(),
        "Repository not found"
    );
}

#[test]
fn a_refusal_carries_the_message_of_its_body() {
    let refusal = |body: &str| {
        let response = Response {
            status: 400,
            headers: Vec::new(),
            body: body.into(),
            omitted: 0,
        };
        Refusal::of(&response).message
    };
    assert_eq!(refusal(r#"{"message":"Not Found"}"#), "Not Found");
    // Forgejo answers some refusals with a bare JSON string.
    assert_eq!(
        refusal(r#""CrossRepositoryDependencies not enabled""#),
        "CrossRepositoryDependencies not enabled"
    );
    assert_eq!(refusal(" plain text\n"), "plain text");
}

#[tokio::test]
async fn repeated_refusable_pages_are_conditional_reads() {
    let server = Server::start(|request| match request.header("If-None-Match") {
        Some("\"v1\"") => (304, Vec::new(), Vec::new()),
        _ => (200, vec!["ETag: \"v1\"".into()], r#"[{"number":7}]"#.into()),
    });
    let memory = crate::transport::memory::Memory::default();
    let account = agent_on(&server, "agent").remembering(memory);
    let repo = repo_on(&server, ForgeKind::GitHub, "team/project");
    for _ in 0..2 {
        let read = repo.refusable_pages(&account, "repos/team/project/issues", &[410]);
        let items = read.await.unwrap().unwrap();
        assert_eq!(items, [serde_json::json!({"number": 7})]);
    }
    let received = server.received();
    assert_eq!(
        received[1].header("If-None-Match"),
        Some("\"v1\""),
        "{received:?}"
    );
}

#[tokio::test]
async fn an_unreadable_answer_to_a_change_is_unanswered_and_to_a_read_is_not() {
    let server = Server::start(|_| (200, Vec::new(), "<html>".into()));
    let repo = repo_on(&server, ForgeKind::GitHub, "team/project");
    let account = agent_on(&server, "agent");
    let endpoint = "repos/team/project/issues/7".to_owned();
    let unanswered = |error: anyhow::Error| {
        error
            .downcast_ref::<crate::items::action::Unanswered>()
            .is_some()
    };
    let read = repo.send(&account, &Request::get(endpoint.clone())).await;
    assert!(!unanswered(read.expect_err("the answer is no JSON")));
    let edit = Request::new(HttpMethod::Patch, endpoint, None);
    let edited = repo.send(&account, &edit).await;
    assert!(unanswered(edited.expect_err("the answer is no JSON")));
}
