use std::{fs, io::Write as _, path::PathBuf, sync::Arc, time::Duration};

use agent_sessions::{Body as EventBody, EventKind, Page};
use shoal_protocol::{
    protocol::{Body, Response, Responses},
    space_names::SpaceSelector,
    transcripts::events::{EventsStart, SessionEvents},
};
use shoal_spaces::spaces::following::bodies::BodyAt;
use tokio::net::UnixStream;

use crate::daemon::Manager;

/// A generous guard against a hang, never the behaviour under test.
const HANG: Duration = Duration::from_secs(60);

/// A line of Claude Code's transcript: the user's message `text`.
fn message(text: &str) -> String {
    format!(r#"{{"type":"user","message":{{"content":"{text}"}}}}"#) + "\n"
}

/// The workspace `work` whose Claude Code session `s1` has the transcript
/// `lines`, and where the transcript is.
async fn session(lines: &str) -> (tempfile::TempDir, Arc<Manager>, SpaceSelector, PathBuf) {
    let (temp, manager) = crate::daemon::test_support::manager().await;
    let checkout = crate::daemon::test_support::repository(temp.path(), "repo");
    let repo = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "work".into(), None, None, None)
        .await
        .unwrap();
    super::spaces_sessions::agent(&manager, &workspace, "claude", "s1")
        .await
        .unwrap();
    let project = manager.paths.home.join(".claude/projects/-work");
    fs::create_dir_all(&project).unwrap();
    let transcript = project.join("s1.jsonl");
    fs::write(&transcript, lines).unwrap();
    let space = manager.named("work").await;
    (temp, manager, space, transcript)
}

/// The frames of a follow of the space's current session's events.
async fn follow(manager: &Arc<Manager>, space: &SpaceSelector) -> Responses<UnixStream> {
    let following = manager
        .spaces
        .events_to_follow(&**manager, space, None, EventsStart::default())
        .await
        .unwrap();
    let (ours, theirs) = UnixStream::pair().unwrap();
    let guard = manager.gates.operation_unless_exiting().await.unwrap();
    let manager = manager.clone();
    tokio::spawn(async move {
        let following = (following, None);
        let spaces = &manager.spaces;
        spaces
            .follow_session_events(&*manager, ours, 1, following, guard)
            .await
    });
    Responses::new(theirs)
}

async fn next(responses: &mut Responses<UnixStream>) -> Body {
    let response: Response = tokio::time::timeout(HANG, responses.next())
        .await
        .unwrap()
        .unwrap();
    response.body
}

async fn next_events(responses: &mut Responses<UnixStream>) -> SessionEvents {
    match next(responses).await {
        Body::SessionEvents(events) => events,
        body => panic!("{}", body.variant_name()),
    }
}

fn texts(events: &SessionEvents) -> Vec<String> {
    let texts = events.events.iter().filter_map(|event| match &event.kind {
        EventKind::UserMessage { text } => Some(text.clone()),
        _ => None,
    });
    texts.collect()
}

#[tokio::test]
async fn an_app_follows_a_session_from_its_end_and_pages_and_fetches_what_came_before() {
    // A result too large to come with its event, then a page's worth of
    // messages, so the follow starts past the result.
    let output = "output line\n".repeat(200_000);
    let result = format!(
        r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"t","content":{}}}]}}}}"#,
        serde_json::to_string(&output).unwrap()
    ) + "\n";
    let earlier: String = (0..300)
        .map(|index| message(&format!("earlier {index}")))
        .collect();
    let (_temp, manager, space, transcript) = session(&format!("{result}{earlier}")).await;
    let mut followed = follow(&manager, &space).await;

    assert!(matches!(
        next(&mut followed).await,
        Body::FollowedSession(_)
    ));
    let end = next_events(&mut followed).await;
    // The result starts the file, and no other record starts in the pages
    // between it and the follow's start.
    let page = manager
        .spaces
        .read_session_page(
            &*manager,
            &space,
            "s1".into(),
            (end.file.clone(), end.identity.clone()),
            Page(0),
        )
        .await
        .unwrap();
    let body = page.events.iter().find_map(|event| match &event.kind {
        EventKind::ToolResult {
            output: EventBody::Preview { range, .. },
            ..
        } => Some(range.clone()),
        _ => None,
    });
    assert!(body.is_some(), "{:?}", page.events);
    let at = BodyAt {
        file: end.file.clone(),
        identity: Some(end.identity.clone()),
        range: body,
    };
    let opened = (manager.spaces).open_session_body(&*manager, &space, "s1".into(), at);
    let opened = opened.await.unwrap();
    // A reader that never reads keeps the body's stream full.
    let (body_ours, _body_theirs) = UnixStream::pair().unwrap();
    let guard = manager.gates.operation_unless_exiting().await.unwrap();
    let streaming = manager.clone();
    tokio::spawn(async move {
        let spaces = &streaming.spaces;
        spaces
            .stream_session_body(body_ours, 2, opened, guard)
            .await
    });
    let mut appended = fs::OpenOptions::new()
        .append(true)
        .open(&transcript)
        .unwrap();
    appended.write_all(message("appended").as_bytes()).unwrap();

    let appended = next_events(&mut followed).await;

    assert_eq!(texts(&appended), ["appended"], "{appended:?}");
    assert_eq!(appended.from, end.to);
    assert!(
        texts(&end).last().is_some_and(|text| text == "earlier 299"),
        "{end:?}"
    );
    let first_on_page = page.events.last().unwrap();
    assert_eq!(first_on_page.offset, page.records.start);
    assert_eq!(
        page.records.end, end.from,
        "the page ends where the follow starts"
    );
}
