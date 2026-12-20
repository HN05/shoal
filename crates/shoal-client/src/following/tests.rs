use std::io;

use futures_util::{SinkExt as _, StreamExt as _};
use shoal_protocol::{
    attaching::AttachCodec,
    model::QueueEntry,
    paths::Paths,
    protocol::{self, Body, Method, Operation, Request, Response, SpaceMethod},
};
use tokio::net::{
    UnixListener,
    unix::{OwnedReadHalf, OwnedWriteHalf},
};
use tokio_util::codec::{FramedRead, FramedWrite};

use super::*;

fn entry() -> QueueEntry {
    serde_json::from_value(serde_json::json!({
        "id": "q1",
        "kind": "launch",
        "repository_id": "repo",
        "name": "ui",
        "agent": "claude",
        "issue_title": null,
        "state": "starting",
        "position": null,
        "created_at": 0,
        "space_id": "ui",
    }))
    .unwrap()
}

fn followed(started: Option<QueueEntry>) -> Followed {
    let viewer = Viewer {
        started: started.map(Box::new),
        ..Viewer::default()
    };
    Followed::Session {
        space: "ui".into(),
        viewer,
    }
}

fn chosen() -> ChosenSession {
    let place = serde_json::from_value(serde_json::json!({"host": "tmux", "place": "%7"}));
    ChosenSession {
        name: "shoal-ui".into(),
        place: place.unwrap(),
    }
}

fn viewer(followed: &Followed) -> &Viewer {
    match followed {
        Followed::Session { viewer, .. } => viewer,
        Followed::Demo { .. } => panic!("not a session"),
    }
}

#[test]
fn a_lost_link_before_a_session_is_chosen_follows_the_start_again() {
    let mut following = followed(Some(entry()));
    let label = following.again(None, "fedora").unwrap();
    assert_eq!(label, "ui");
    // It asks the same way again, still following the start.
    let asked = viewer(&following);
    assert!(asked.again.is_none() && asked.started.is_some());

    let mut plain = followed(None);
    let lost = plain.again(None, "fedora").unwrap_err();
    let lost = format!("{lost:#}");
    assert!(lost.contains("before it chose a session"), "{lost}");
}

#[test]
fn a_lost_link_once_a_session_is_chosen_returns_to_its_place() {
    let mut following = followed(Some(entry()));
    let label = following
        .again(Some(&Shown::Session(chosen())), "fedora")
        .unwrap();
    assert_eq!(label, "shoal-ui");
    assert_eq!(viewer(&following).again, Some(chosen().place));
}

#[test]
fn a_resumed_session_returns_to_its_place_after_another_lost_link() {
    let place = chosen().place;
    let mut resumed = Followed::Session {
        space: "ui".into(),
        viewer: Viewer {
            again: Some(place.clone()),
            ..Viewer::default()
        },
    };
    let label = resumed.again(None, "fedora").unwrap();
    assert_eq!(label, "the session");
    assert_eq!(viewer(&resumed).again, Some(place));
}

#[test]
fn a_lost_link_while_a_conversation_shows_attaches_anew() {
    let mut following = followed(None);

    let label = following
        .again(Some(&Shown::Conversation), "fedora")
        .unwrap();

    assert_eq!(label, "the conversation");
    // The next attach finds the conversation as the first one did.
    let asked = viewer(&following);
    assert!(asked.again.is_none() && asked.started.is_none());
}

#[test]
fn a_demo_follows_its_demo_again() {
    let mut demo = Followed::Demo {
        space: "ui".into(),
        name: "tui".into(),
        terminal: Terminal::default(),
    };
    assert_eq!(demo.again(None, "fedora").unwrap(), "demo tui");
}

#[test]
fn a_link_that_is_down_counts_as_lost_and_a_refusal_does_not() {
    let unreachable = protocol::RemoteError {
        code: protocol::ErrorCode::MachineUnreachable,
        message: "machine fedora is offline".into(),
    };
    assert!(lost(&anyhow::Error::new(unreachable)));
    let closed = io::Error::from(io::ErrorKind::UnexpectedEof);
    assert!(lost(&anyhow::Error::new(closed).context("read the reply")));
    let refused = io::Error::from(io::ErrorKind::ConnectionRefused);
    assert!(lost(&anyhow::Error::new(refused)));

    assert!(!lost(&anyhow::anyhow!("space ui is outside your scope")));
}

/// A hang guard, not the behavior under test.
async fn bounded<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(60), future)
        .await
        .expect("the follower stalled")
}

struct Attached {
    keys: FramedRead<OwnedReadHalf, AttachCodec<ToSession>>,
    screen: FramedWrite<OwnedWriteHalf, AttachCodec<FromSession>>,
}

async fn answer(listener: &UnixListener) -> anyhow::Result<(Viewer, Attached)> {
    let (mut stream, _) = bounded(listener.accept()).await?;
    let request: Request = protocol::read(&mut stream).await?;
    let Method::Operation(Operation::Space(SpaceMethod::AttachSession { viewer, .. })) =
        request.method
    else {
        panic!("not an attach: {:?}", request.method);
    };
    protocol::write(&mut stream, &Response::new(request.id, Body::Ok)).await?;
    let (keys, screen) = stream.into_split();
    let attached = Attached {
        keys: FramedRead::new(keys, AttachCodec::default()),
        screen: FramedWrite::new(screen, AttachCodec::default()),
    };
    Ok((viewer, attached))
}

async fn next(follower: &mut Follower) -> Event {
    bounded(follower.events.recv()).await.expect("an event")
}

async fn sent(attached: &mut Attached) -> ToSession {
    let frame = bounded(attached.keys.next()).await;
    frame.expect("a frame").unwrap()
}

async fn send(attached: &mut Attached, frame: FromSession) {
    attached.screen.send(frame).await.unwrap();
}

#[tokio::test]
async fn a_dropped_link_attaches_again_to_the_chosen_place_with_the_last_size() -> anyhow::Result<()>
{
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = Paths::for_test(temp.path());
    paths.prepare()?;
    let listener = UnixListener::bind(&paths.socket)?;
    let size = |rows, columns| TerminalSize { rows, columns };
    let mut followed = followed(None);
    if let Followed::Session { viewer, .. } = &mut followed {
        viewer.terminal.size = Some(size(24, 80));
    }
    let mut follower = follow(&paths, followed, "fedora".into(), Again::OnceAttached);

    let (asked, mut attached) = answer(&listener).await?;
    assert_eq!(asked.again, None);
    assert_eq!(sent(&mut attached).await, ToSession::Resize(size(24, 80)));
    assert!(matches!(next(&mut follower).await, Event::Attached));
    send(&mut attached, FromSession::Session(chosen())).await;
    assert!(matches!(next(&mut follower).await, Event::Chosen(_)));
    drop(attached);
    let Event::Lost { running, wait } = next(&mut follower).await else {
        panic!("the link did not drop");
    };
    assert_eq!((running.as_str(), wait), ("shoal-ui", FIRST_WAIT));

    // Keys typed while the link is down go nowhere; the size waits.
    follower.input.send(ToSession::Keys(b"lost".to_vec()))?;
    follower.input.send(ToSession::Resize(size(40, 120)))?;
    let (asked, mut attached) = answer(&listener).await?;
    assert_eq!(asked.again, Some(chosen().place));
    assert_eq!(sent(&mut attached).await, ToSession::Resize(size(40, 120)));
    assert!(matches!(next(&mut follower).await, Event::Attached));
    follower.input.send(ToSession::Keys(b"back".to_vec()))?;
    assert_eq!(sent(&mut attached).await, ToSession::Keys(b"back".to_vec()));

    send(&mut attached, FromSession::Left(true)).await;
    send(&mut attached, FromSession::Exited(3)).await;
    let Event::Ended(ended) = next(&mut follower).await else {
        panic!("the attach did not end");
    };
    assert_eq!(
        ended,
        Ended {
            code: 3,
            open: true
        }
    );
    Ok(())
}

#[tokio::test]
async fn a_dropped_link_while_a_conversation_shows_attaches_anew() -> anyhow::Result<()> {
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = Paths::for_test(temp.path());
    paths.prepare()?;
    let listener = UnixListener::bind(&paths.socket)?;
    let mut follower = follow(&paths, followed(None), "fedora".into(), Again::OnceAttached);

    let (_, mut attached) = answer(&listener).await?;
    assert!(matches!(next(&mut follower).await, Event::Attached));
    send(&mut attached, FromSession::Conversation).await;
    assert!(matches!(next(&mut follower).await, Event::Conversation));
    drop(attached);
    let Event::Lost { running, .. } = next(&mut follower).await else {
        panic!("the link did not drop");
    };
    assert_eq!(running, "the conversation");

    let (asked, _attached) = answer(&listener).await?;
    assert_eq!(asked.again, None);
    assert!(matches!(next(&mut follower).await, Event::Attached));
    Ok(())
}

#[tokio::test]
async fn a_move_of_the_space_attaches_anew_on_its_new_machine() -> anyhow::Result<()> {
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = Paths::for_test(temp.path());
    paths.prepare()?;
    let listener = UnixListener::bind(&paths.socket)?;
    let followed = followed(Some(entry()));
    let mut follower = follow(&paths, followed, "fedora".into(), Again::OnceAttached);

    let (_, mut attached) = answer(&listener).await?;
    assert!(matches!(next(&mut follower).await, Event::Attached));
    send(&mut attached, FromSession::Session(chosen())).await;
    assert!(matches!(next(&mut follower).await, Event::Chosen(_)));
    send(&mut attached, FromSession::Moved("laptop".into())).await;
    send(&mut attached, FromSession::Exited(0)).await;
    let event = next(&mut follower).await;
    assert!(
        matches!(&event, Event::Moved { machine } if machine == "laptop"),
        "{event:?}"
    );

    // Neither the session chosen on the first machine nor the start it
    // followed is on the new one.
    let (asked, attached) = answer(&listener).await?;
    assert_eq!((asked.again, asked.started), (None, None));
    assert!(matches!(next(&mut follower).await, Event::Attached));
    drop(attached.screen);
    let event = next(&mut follower).await;
    assert!(
        matches!(&event, Event::Failed(error) if format!("{error:#}").contains("machine laptop")),
        "{event:?}"
    );
    Ok(())
}

#[tokio::test]
async fn a_first_attach_that_finds_no_daemon_fails() {
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let paths = Paths::for_test(temp.path());
    paths.prepare().unwrap();
    let mut follower = follow(&paths, followed(None), "fedora".into(), Again::OnceAttached);
    let event = next(&mut follower).await;
    assert!(matches!(event, Event::Failed(_)), "{event:?}");
}

#[tokio::test]
async fn input_sent_while_the_link_is_down_never_reaches_an_attach_that_is_ready() {
    let (sender, frames) = mpsc::unbounded_channel();
    let mut input = Input { frames, size: None };
    let size = TerminalSize {
        rows: 40,
        columns: 120,
    };
    sender.send(ToSession::Keys(b"lost".to_vec())).unwrap();
    sender.send(ToSession::Resize(size)).unwrap();
    input.while_down(std::future::ready(())).await;
    assert_eq!(input.size, Some(size));
    assert!(
        input.frames.try_recv().is_err(),
        "a frame waits for the attach"
    );
}
