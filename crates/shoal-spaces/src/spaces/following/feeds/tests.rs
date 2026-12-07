use std::{fs, io::Write as _, path::Path, sync::Arc};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    integrations::IntegrationKind,
    transcripts::{self, Environments, FollowedSession, ReportedSession},
};

use super::{Fed, Feeds, Shared};
use crate::spaces::following::SessionSource;

const SESSION: &str = "01a0e357-a588-7ab1-a6f6-3736a0e056b6";

/// A user's message to Codex, as a line of its rollout.
fn message(text: &str) -> String {
    format!(r#"{{"type":"event_msg","payload":{{"type":"user_message","message":"{text}"}}}}"#)
        + "\n"
}

/// A Codex session under `home`, its rollout holding `first`, and where the
/// rollout is.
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

    let (Fed::Events(first), Fed::Events(second)) =
        (first.recv().await.unwrap(), second.recv().await.unwrap())
    else {
        panic!("the feed failed");
    };
    assert!(Arc::ptr_eq(&first, &second), "one parse for every follower");
    assert_eq!((first.from, first.events.len()), (start, 1), "{first:?}");
    assert_eq!(first.events[0].offset, start);
}

#[tokio::test]
async fn a_feed_starts_a_file_at_its_last_line_and_one_it_finds_later_at_its_start() {
    let home = tempfile::tempdir().unwrap();
    let complete = message("whole");
    let (source, rollout) = session(home.path(), &format!("{complete}{{\"type\""));
    let feed = Feeds::default().feed(&source).await.unwrap();
    let later = rollout.with_file_name(format!("rollout-2026-12-07T11-00-00-{SESSION}.jsonl"));
    fs::write(&later, message("later")).unwrap();
    Shared::step(feed.shared.clone()).await.unwrap();

    let mut ends: Vec<_> = feed
        .ends()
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
    let [before] = feed.ends().try_into().unwrap();

    fs::write(&rollout, message("after")).unwrap();
    Shared::step(feed.shared.clone()).await.unwrap();

    let Fed::Events(reset) = fed.recv().await.unwrap() else {
        panic!("the feed failed");
    };
    assert!(reset.reset, "{reset:?}");
    assert_ne!(reset.identity, before.identity);
}
