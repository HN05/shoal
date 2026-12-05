use std::sync::Arc;

use shoal_protocol::hub::link::{Call, Reply};
use tokio::sync::mpsc;

use super::{Answering, Incoming, Outgoing, pair, relay};
use crate::{
    compression::tests::noise,
    session::{Calls, Side, open, serve},
};

/// The answering side's ends of the streams a link's calls asked for.
type Answered = (Outgoing, Option<Incoming>);

/// A link over memory whose hub answers [`Call::FollowAlerts`] with a
/// stream, and [`Call::Stay`] with a duplex one, whose ends come on the
/// receiver; and the member's calls.
fn linked() -> (Arc<Calls>, mpsc::UnboundedReceiver<Answered>) {
    let (member, hub) = tokio::io::duplex(1 << 16);
    let (calls, served) = open(member, Side::Member, "the hub");
    let serving = calls.clone();
    tokio::spawn(async move {
        let answer = |_, _: Answering| std::future::ready((Reply::Left, ()));
        let pending = std::future::pending();
        serve(served, &serving, &Default::default(), answer, pending).await
    });
    let (hub_calls, served) = open(hub, Side::Hub, "the member");
    let (answered, ends) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let answer = |call, answering: Answering| {
            let reply = match call {
                Call::FollowAlerts => Some(answering.streams(false)),
                Call::Stay => Some(answering.streams(true)),
                _ => None,
            };
            let reply = match reply {
                Some(ends) => {
                    let _ = answered.send(ends);
                    Reply::Streaming
                }
                None => Reply::Left,
            };
            std::future::ready((reply, ()))
        };
        let pending = std::future::pending();
        serve(served, &hub_calls, &Default::default(), answer, pending).await
    });
    (calls, ends)
}

/// Everything `incoming` brings until it ends.
async fn read_all(incoming: &mut Incoming) -> Vec<u8> {
    let mut all = Vec::new();
    while let Some(bytes) = incoming.next().await.unwrap() {
        all.extend(bytes);
    }
    all
}

#[tokio::test]
async fn a_stalled_stream_holds_up_neither_calls_nor_other_streams() {
    let (calls, mut ends) = linked();
    let _stalled = calls.stream(Call::FollowAlerts).await.unwrap();
    let (mut stalled_writer, _) = ends.recv().await.unwrap();
    let flooding = tokio::spawn(async move { stalled_writer.write(&noise(4 << 20)).await });
    let mut other = calls.stream(Call::FollowAlerts).await.unwrap();
    let (mut other_writer, _) = ends.recv().await.unwrap();
    let bytes = noise(1 << 20);
    let written = bytes.clone();
    // Past a stream's first window, so it goes as it is read.
    tokio::spawn(async move {
        other_writer.write(&written).await.unwrap();
        other_writer.end(None).await;
    });
    assert!(
        read_all(&mut other).await == bytes,
        "the other stream changed"
    );
    let reply = calls.call(Call::Leave).await.unwrap();
    assert!(matches!(reply, Reply::Left), "{reply:?}");
    assert!(!flooding.is_finished());
}

#[tokio::test]
async fn a_duplex_stream_carries_each_side_s_bytes_to_the_other() {
    let (calls, mut ends) = linked();
    let (mut down, mut up) = calls.duplex(Call::Stay).await.unwrap();
    let (mut to_caller, from_caller) = ends.recv().await.unwrap();
    let mut from_caller = from_caller.unwrap();
    up.write(b"up").await.unwrap();
    up.end(None).await;
    assert_eq!(read_all(&mut from_caller).await, b"up");
    to_caller.write(b"down").await.unwrap();
    // Its end waits until the caller dropped the stream.
    let ended = tokio::spawn(to_caller.end(None));
    assert_eq!(read_all(&mut down).await, b"down");
    drop((down, from_caller));
    ended.await.unwrap();
}

#[tokio::test]
async fn a_reader_that_stops_stops_its_writer() {
    let (calls, mut ends) = linked();
    let incoming = calls.stream(Call::FollowAlerts).await.unwrap();
    let (mut outgoing, _) = ends.recv().await.unwrap();
    drop(incoming);
    outgoing.closed().await;
    assert!(outgoing.write(b"unread").await.is_err());
}

#[tokio::test]
async fn a_relay_passes_each_chunk_on_whole() {
    let (mut reader, relayed) = pair();
    let (incoming, mut writer) = pair();
    tokio::spawn(relay(incoming, relayed));
    // A chunk that compresses, and others that do not.
    let mut bytes = vec![7; 1000];
    bytes.extend(noise(1 << 20));
    let written = bytes.clone();
    tokio::spawn(async move {
        writer.write(&written).await.unwrap();
        writer.end(None).await;
    });
    assert!(
        read_all(&mut reader).await == bytes,
        "the relay changed the bytes"
    );
}

#[tokio::test]
async fn a_writer_that_fails_ends_its_stream_with_the_error() {
    let (mut incoming, mut outgoing) = pair();
    outgoing.write(b"partial").await.unwrap();
    tokio::spawn(outgoing.end(Some("the session's machine left".into())));
    assert_eq!(incoming.next().await.unwrap().unwrap(), b"partial");
    let error = incoming.next().await.unwrap_err().to_string();
    assert!(error.contains("machine left"), "{error}");
}

#[tokio::test]
async fn a_writer_dropped_before_its_end_fails_its_stream() {
    let (mut incoming, mut outgoing) = pair();
    outgoing.write(b"partial").await.unwrap();
    drop(outgoing);
    assert_eq!(incoming.next().await.unwrap().unwrap(), b"partial");
    let error = incoming.next().await.unwrap_err().to_string();
    assert!(error.contains("its writer stopped"), "{error}");
}

#[tokio::test]
async fn a_duplex_writer_dropped_before_its_end_fails_what_the_other_side_reads() {
    let (calls, mut ends) = linked();
    let (mut down, up) = calls.duplex(Call::Stay).await.unwrap();
    let (to_caller, from_caller) = ends.recv().await.unwrap();
    let mut from_caller = from_caller.unwrap();
    // Each side still reads the other direction, which keeps the stream open.
    drop(up);
    let error = from_caller.next().await.unwrap_err().to_string();
    assert!(error.contains("its writer stopped"), "{error}");
    drop(to_caller);
    let error = down.next().await.unwrap_err().to_string();
    assert!(error.contains("its writer stopped"), "{error}");
}

#[tokio::test(start_paused = true)]
async fn a_duplex_answer_whose_end_cannot_go_resets_its_stream() {
    let (asked, answering) = super::exchange();
    let (mut outgoing, _from_caller) = answering.streams(true);
    let (mut down, _up) = asked.duplex();
    // A chunk's frame that fills what the stream over memory holds, so its
    // end cannot go until the caller reads.
    let bytes = noise((1 << 16) - 5);
    outgoing.write(&bytes).await.unwrap();
    outgoing.end(None).await;
    assert_eq!(down.next().await.unwrap().unwrap(), bytes);
    let error = down.next().await.unwrap_err().to_string();
    assert!(error.contains("dropped"), "{error}");
}

#[tokio::test]
async fn a_writer_cancelled_partway_through_a_frame_resets_its_stream() {
    let (mut incoming, mut outgoing) = pair();
    let bytes = noise(1 << 20);
    tokio::select! {
        biased;
        _ = outgoing.write(&bytes) => panic!("wrote more than the stream holds unread"),
        () = tokio::task::yield_now() => {}
    }
    drop(outgoing);
    let error = loop {
        match incoming.next().await {
            Ok(Some(_)) => continue,
            Ok(None) => panic!("the stream ended as written whole"),
            Err(error) => break error.to_string(),
        }
    };
    assert!(error.contains("dropped"), "{error}");
}

#[tokio::test]
async fn an_end_after_a_write_cancelled_partway_resets_its_stream() {
    let (mut incoming, mut outgoing) = pair();
    let bytes = noise(1 << 20);
    tokio::select! {
        biased;
        _ = outgoing.write(&bytes) => panic!("wrote more than the stream holds unread"),
        () = tokio::task::yield_now() => {}
    }
    outgoing.end(None).await;
    let error = incoming.next().await.unwrap_err().to_string();
    assert!(error.contains("dropped"), "{error}");
}

#[tokio::test]
async fn a_duplex_reader_dropped_before_its_end_holds_up_no_writer() {
    let (calls, mut ends) = linked();
    let (down, mut up) = calls.duplex(Call::Stay).await.unwrap();
    let (mut to_caller, from_caller) = ends.recv().await.unwrap();
    // Each side drops what it reads, and writes past a stream's window
    // while its writer keeps the stream open.
    drop((down, from_caller));
    up.write(&noise(1 << 20)).await.unwrap();
    to_caller.write(&noise(1 << 20)).await.unwrap();
}

#[tokio::test]
async fn a_caller_that_ended_its_side_and_dropped_its_reader_is_gone() {
    let (calls, mut ends) = linked();
    let (down, up) = calls.duplex(Call::Stay).await.unwrap();
    let (_to_caller, from_caller) = ends.recv().await.unwrap();
    let mut from_caller = from_caller.unwrap();
    up.end(None).await;
    drop(down);
    assert!(from_caller.next().await.unwrap().is_none());
    tokio::time::timeout(HANG, from_caller.gone())
        .await
        .unwrap();
}

/// How long a test waits for what must come, as a guard against a hang.
const HANG: std::time::Duration = std::time::Duration::from_secs(60);

#[tokio::test(start_paused = true)]
async fn an_end_cancelled_partway_resets_its_stream() {
    let (asked, answering) = super::exchange();
    let (mut outgoing, _from_caller) = answering.streams(true);
    let (mut down, _up) = asked.duplex();
    // A chunk's frame that fills what the stream over memory holds, so its
    // end cannot go until the caller reads.
    let bytes = noise((1 << 16) - 5);
    outgoing.write(&bytes).await.unwrap();
    tokio::select! {
        biased;
        () = outgoing.end(None) => panic!("an end went that the stream cannot hold"),
        () = tokio::task::yield_now() => {}
    }
    assert_eq!(down.next().await.unwrap().unwrap(), bytes);
    let error = down.next().await.unwrap_err().to_string();
    assert!(error.contains("dropped"), "{error}");
}

#[tokio::test]
async fn a_duplex_relay_ends_once_its_caller_ended_its_side_and_left() {
    // The caller's stream through the hub, and the hub's to the machine
    // that answers, which writes nothing.
    let (caller, hub_answering) = super::exchange();
    let (down, up) = caller.duplex();
    let (to_caller, from_caller) = hub_answering.streams(true);
    let (hub_asking, answerer) = super::exchange();
    let (from_answerer, to_answerer) = hub_asking.duplex();
    let (_idle, _answerer_reads) = answerer.streams(true);
    let downstream = tokio::spawn(relay(from_answerer, to_caller));
    tokio::spawn(relay(from_caller.unwrap(), to_answerer));
    up.end(None).await;
    drop(down);
    tokio::time::timeout(HANG, downstream)
        .await
        .unwrap()
        .unwrap();
}
