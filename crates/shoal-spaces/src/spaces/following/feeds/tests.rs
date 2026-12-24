use shoal_core::test_support::stalls::guard;
use std::{fs, io::Write as _, path::Path, sync::Arc};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    integrations::IntegrationKind,
    transcripts::{self, Environments, FollowedSession, ReportedSession},
};

use super::{Fed, Feeds, Reading, Shared};
use crate::spaces::following::SessionSource;

const SESSION: &str = "01a0e357-a588-7ab1-a6f6-3736a0e056b6";

fn message(text: &str) -> String {
    format!(r#"{{"type":"event_msg","payload":{{"type":"user_message","message":"{text}"}}}}"#)
        + "\n"
}

fn session(home: &Path, first: &str) -> (SessionSource, std::path::PathBuf) {
    let day = home.join(".codex/sessions/2026/12/07");
    fs::create_dir_all(&day).unwrap();
    let rollout = day.join(format!("rollout-2026-12-07T10-00-00-{SESSION}.jsonl"));
    fs::write(&rollout, first).unwrap();
    let source = SessionSource {
        session: FollowedSession {
            session: ReportedSession {
                agent: "codex".into(),
                session: SESSION.into(),
                execution: None,
                current: true,
                continued_from: None,
            },
            integration: IntegrationKind::Codex,
            space: SpaceId::generate(),
        },
        store: transcripts::store(IntegrationKind::Codex).unwrap(),
        environments: Arc::new(Environments::recorded(home, &[])),
    };
    (source, rollout)
}

#[tokio::test]
async fn every_follower_takes_the_events_of_one_parse_of_what_is_appended() {
    let home = tempfile::tempdir().unwrap();
    let (source, rollout) = session(home.path(), &message("before"));
    let feeds = Feeds::default();
    let feed = feeds.feed(&source).await.unwrap();
    let again = feeds.feed(&source).await.unwrap();
    assert!(Arc::ptr_eq(&feed, &again), "a session has one feed");
    let (mut first, mut second) = (feed.subscribe(), again.subscribe());
    let start = fs::metadata(&rollout).unwrap().len();

    let mut file = fs::OpenOptions::new().append(true).open(&rollout).unwrap();
    file.write_all(message("appended").as_bytes()).unwrap();
    Shared::step(feed.shared.clone()).await.unwrap();

    let (Fed::Events(first), Fed::Events(second)) = (
        guard("the first follower's events", first.recv())
            .await
            .unwrap(),
        guard("the second follower's events", second.recv())
            .await
            .unwrap(),
    ) else {
        panic!("the feed failed");
    };
    assert!(Arc::ptr_eq(&first, &second), "one parse for every follower");
    assert_eq!((first.from, first.events.len()), (start, 1), "{first:?}");
    assert_eq!(first.events[0].offset, start);
}

#[tokio::test]
async fn spaces_that_report_one_session_id_follow_it_in_feeds_of_their_own() {
    let home = tempfile::tempdir().unwrap();
    let (source, _) = session(home.path(), &message("before"));
    let mut other = source.clone();
    other.session.space = SpaceId::generate();
    let feeds = Feeds::default();

    let (feed, others) = (
        feeds.feed(&source).await.unwrap(),
        feeds.feed(&other).await.unwrap(),
    );

    assert!(!Arc::ptr_eq(&feed, &others), "each space has its own feed");
}

#[tokio::test]
async fn a_feed_starts_a_file_at_its_last_page_and_one_it_finds_later_at_its_start() {
    let home = tempfile::tempdir().unwrap();
    let complete = message("whole");
    let (source, rollout) = session(home.path(), &format!("{complete}{{\"type\""));
    let feed = Feeds::default().feed(&source).await.unwrap();
    let later = rollout.with_file_name(format!("rollout-2026-12-07T11-00-00-{SESSION}.jsonl"));
    fs::write(&later, message("later")).unwrap();
    Shared::step(feed.shared.clone()).await.unwrap();

    let mut ends: Vec<_> = feed
        .ends()
        .await
        .unwrap()
        .into_iter()
        .map(|end| (end.path, end.whole_to))
        .collect();
    ends.sort();

    let later_end = message("later").len() as u64;
    assert_eq!(
        ends,
        [(rollout, complete.len() as u64), (later, later_end)],
        "a partial line waits, and a new file is read whole"
    );
}

#[tokio::test]
async fn a_file_written_again_in_place_starts_over_as_a_reset_with_its_new_identity() {
    let home = tempfile::tempdir().unwrap();
    let (source, rollout) = session(home.path(), &message("before"));
    let feed = Feeds::default().feed(&source).await.unwrap();
    let mut fed = feed.subscribe();
    let [before] = feed.ends().await.unwrap().try_into().unwrap();

    fs::write(&rollout, message("after")).unwrap();
    Shared::step(feed.shared.clone()).await.unwrap();

    let Fed::Events(reset) = guard("the fed events", fed.recv()).await.unwrap() else {
        panic!("the feed failed");
    };
    assert!(reset.reset, "{reset:?}");
    assert_ne!(reset.identity, before.identity);
}

#[tokio::test]
async fn usage_appended_past_the_handoff_names_the_model_read_before() {
    let home = tempfile::tempdir().unwrap();
    let context = r#"{"type":"turn_context","payload":{"model":"gpt-6-sol"}}"#;
    let usage =
        r#"{"type":"token_usage_record","payload":{"response_id":"r","usage":{"input_tokens":5}}}"#;
    let (source, rollout) = session(home.path(), &format!("{context}\n"));
    let feed = Feeds::default().feed(&source).await.unwrap();
    let mut fed = feed.subscribe();

    let mut file = fs::OpenOptions::new().append(true).open(&rollout).unwrap();
    file.write_all(format!("{usage}\n").as_bytes()).unwrap();
    Shared::step(feed.shared.clone()).await.unwrap();

    let Fed::Events(appended) = guard("the fed events", fed.recv()).await.unwrap() else {
        panic!("the feed failed");
    };
    let [event] = appended.events.as_slice() else {
        panic!("{appended:?}");
    };
    let agent_sessions::EventKind::Usage(usage) = &event.kind else {
        panic!("{event:?}");
    };
    assert_eq!(usage.model.as_deref(), Some("gpt-6-sol"));
}

#[test]
fn a_description_it_finds_is_read_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agent-a.meta.json");
    fs::write(
        &path,
        "{\n  \"toolUseId\": \"t\",\n  \"description\": \"Review\"\n}",
    )
    .unwrap();
    let file = std::path::PathBuf::from("p/s/subagents/agent-a.meta.json");
    let mut reading = Reading {
        parser: agent_sessions::Session::new(agent_sessions::ClaudeCode::default()),
        files: Default::default(),
        looked: false,
    };
    let identity = crate::spaces::following::rollouts::identity(&path);
    let size = fs::metadata(&path).unwrap().len();

    reading.place(&file, path, &identity, size).unwrap();
    let read = reading.read_more(file, identity, size).unwrap().unwrap();

    assert_eq!(read.from, 0);
    let told = read.events.iter().any(|event| {
        matches!(&event.kind, agent_sessions::EventKind::Subagent { name, .. } if name.as_deref() == Some("Review"))
    });
    assert!(told, "{:?}", read.events);
}
