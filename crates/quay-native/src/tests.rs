use std::time::Duration;

use quay_core::{
    Config, Model, Msg,
    effects::{DaemonEffect, Effect},
};
use shoal_client::connection::Connector;
use shoal_protocol::{env::Environment, paths::Paths, time::UnixTime};

use crate::{App, Runtime};

/// A generous bound on a wait that should end at once, so a regression
/// fails instead of hanging.
const HANG_GUARD: Duration = Duration::from_secs(60);

/// A connector to a daemon that is not running, in a state directory of its
/// own.
fn absent_daemon(state: &tempfile::TempDir) -> Connector {
    Connector {
        paths: Paths::new(
            &Environment::from_iter([("HOME", state.path())]),
            Some(state.path().to_owned()),
        )
        .unwrap(),
        scope: None,
    }
}

/// Apply the runtime's reports until `done` holds of the app.
async fn until(app: &mut App, done: impl Fn(&App) -> bool) {
    let wait = async {
        while !done(app) {
            app.next().await;
        }
    };
    tokio::time::timeout(HANG_GUARD, wait).await.unwrap();
}

fn notices(app: &App) -> Vec<(String, String)> {
    (app.model().screen().notices.into_iter())
        .map(|notice| (notice.title, notice.detail))
        .collect()
}

#[tokio::test(flavor = "current_thread")]
async fn a_daemon_that_cannot_be_reached_shows_as_a_lost_source() {
    let state = tempfile::tempdir().unwrap();
    let (mut app, shell) = App::start(absent_daemon(&state), Config::default());
    assert!(shell.is_empty());
    until(&mut app, |app| !notices(app).is_empty()).await;
    let (title, detail) = &notices(&app)[0];
    assert_eq!(title, "Connection lost");
    assert!(detail.contains("connect to"), "{detail}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_write_the_daemon_cannot_take_rolls_back_with_its_reason() {
    let state = tempfile::tempdir().unwrap();
    let (mut app, _) = App::start(absent_daemon(&state), Config::default());
    app.send(Msg::Rename {
        space: "w1".into(),
        name: "Renamed".to_owned(),
    });
    assert_eq!(app.model().writes().pending().count(), 1);
    until(&mut app, |app| app.model().writes().pending().count() == 0).await;
    let notices = notices(&app);
    assert!(
        (notices.iter())
            .any(|(title, detail)| title == "Rename refused" && detail.contains("connect to")),
        "{notices:?}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn writes_are_answered_in_the_order_they_were_made() {
    let state = tempfile::tempdir().unwrap();
    let (mut runtime, mut messages) = Runtime::new(absent_daemon(&state));
    let (mut model, _) = Model::new(Config::default(), UnixTime::EPOCH, None);
    let mut sent = Vec::new();
    for (space, name) in [("w1", "One"), ("w2", "Two"), ("w3", "Three")] {
        let rename = Msg::Rename {
            space: space.into(),
            name: name.to_owned(),
        };
        for effect in model.update(rename) {
            if let Effect::Daemon(DaemonEffect::Write { id, .. }) = &effect {
                sent.push(*id);
            }
            runtime.run(effect);
        }
    }
    let mut answered = Vec::new();
    while answered.len() < sent.len() {
        let msg = tokio::time::timeout(HANG_GUARD, messages.recv())
            .await
            .unwrap();
        if let Some(Msg::WriteRefused { id, .. }) = msg {
            answered.push(id);
        }
    }
    assert_eq!(answered, sent);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_session_that_cannot_be_followed_is_reported_lost_and_followed_again() {
    let state = tempfile::tempdir().unwrap();
    let (messages, mut reported) = tokio::sync::mpsc::unbounded_channel();
    let follow = crate::sessions::follow(absent_daemon(&state), "w1".into(), messages);
    let following = tokio::spawn(follow);
    for _ in 0..2 {
        let Some(Msg::SessionLost { space, reason }) = reported.recv().await else {
            panic!("expected the loss of the follow");
        };
        assert_eq!(space, "w1");
        assert!(reason.contains("connect to"), "{reason}");
    }
    drop(reported);
    tokio::time::timeout(HANG_GUARD, following)
        .await
        .unwrap()
        .unwrap();
}
