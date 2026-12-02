use shoal_protocol::hub::link::{Call, Frame, Reply, STREAM_WINDOW};
use tokio::io::{AsyncReadExt as _, BufReader};

use super::{Incoming, Outgoing};
use crate::{
    compression::tests::noise,
    test_support::{Linked, linked},
    transport::{Channel, tests::bulky},
};

impl Linked {
    /// A new duplex stream: the opener's ends, then the other side's.
    fn duplex(&self) -> ((Incoming, Outgoing), (Incoming, Outgoing)) {
        let (down, up) = self.opener.streams().open_duplex();
        let (to_opener, from_opener) = self.writer.streams().answering(down.number(), true);
        ((down, up), (from_opener.unwrap(), to_opener))
    }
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
    let link = linked();
    let (mut stalled, mut stalled_writer) = link.stream();
    let (mut other, other_writer) = link.stream();
    let more_than_its_credit = noise(STREAM_WINDOW as usize * 2);
    let write = tokio::spawn(async move {
        stalled_writer.write(&more_than_its_credit).await.unwrap();
        stalled_writer.end(None).await;
    });
    let writing = tokio::spawn(async move {
        let mut other_writer = other_writer;
        other_writer.write(b"other bytes").await.unwrap();
        other_writer.end(None).await;
    });
    assert_eq!(read_all(&mut other).await, b"other bytes");
    writing.await.unwrap();
    assert!(matches!(
        link.opener.call(Call::Members).await.unwrap(),
        Reply::Left
    ));
    assert!(!write.is_finished());
    // Read, the stalled stream goes on to its end.
    assert_eq!(
        read_all(&mut stalled).await.len(),
        STREAM_WINDOW as usize * 2
    );
    write.await.unwrap();
}

#[tokio::test]
async fn a_duplex_stream_carries_each_side_s_bytes_under_its_own_credit() {
    let link = linked();
    let ((mut down, mut up), (mut from_opener, mut to_opener)) = link.duplex();
    // The other side stalls on what the opener sends past its credit,
    // while its own bytes still reach the opener.
    let more_than_its_credit = noise(STREAM_WINDOW as usize * 2);
    let sending = tokio::spawn(async move {
        up.write(&more_than_its_credit).await.unwrap();
        up.end(None).await;
    });
    to_opener.write(b"from the demo").await.unwrap();
    to_opener.end(None).await;
    assert_eq!(read_all(&mut down).await, b"from the demo");
    assert!(matches!(
        link.writer.call(Call::Members).await.unwrap(),
        Reply::Left
    ));
    assert!(!sending.is_finished());
    assert_eq!(
        read_all(&mut from_opener).await.len(),
        STREAM_WINDOW as usize * 2
    );
    sending.await.unwrap();
}

#[tokio::test]
async fn a_duplex_stream_s_numbers_name_no_stream_the_other_side_opened() {
    let link = linked();
    // Both sides open their first stream, each numbered 1.
    let ((down, mut up), (mut from_opener, _to_opener)) = link.duplex();
    let mut theirs = link.writer.streams().open();
    let (mut writing_theirs, _) = link.opener.streams().answering(theirs.number(), false);
    assert_eq!(down.number(), theirs.number());
    up.write(b"up").await.unwrap();
    writing_theirs.write(b"theirs").await.unwrap();
    assert_eq!(from_opener.next().await.unwrap().unwrap(), b"up");
    assert_eq!(theirs.next().await.unwrap().unwrap(), b"theirs");
    // Closing the other side's stream leaves the opener's writing.
    drop(theirs);
    writing_theirs.closed().await;
    up.write(b"still read").await.unwrap();
    assert_eq!(from_opener.next().await.unwrap().unwrap(), b"still read");
}

#[tokio::test]
async fn credit_counts_a_chunk_s_bytes_as_they_cross_the_link() {
    let link = linked();
    let (mut incoming, mut outgoing) = link.stream();
    // Compressed, these come to far less than the window, so they all go
    // before the reader takes any.
    let compressible = vec![7; STREAM_WINDOW as usize * 4];
    outgoing.write(&compressible).await.unwrap();
    outgoing.end(None).await;
    assert_eq!(read_all(&mut incoming).await, compressible);
}

#[tokio::test]
async fn a_relay_passes_each_chunk_on_whole() {
    let (from, to) = (linked(), linked());
    let (mut reader, relayed) = to.stream();
    let (incoming, mut writer) = from.stream();
    tokio::spawn(super::relay(incoming, relayed));
    // A chunk that compresses, and others that do not, past the window.
    let mut bytes = vec![7; 1000];
    bytes.extend(noise(STREAM_WINDOW as usize * 2));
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
async fn a_reader_that_stops_stops_its_writer() {
    let link = linked();
    let (incoming, mut outgoing) = link.stream();
    drop(incoming);
    outgoing.closed().await;
    assert!(outgoing.write(b"unread").await.is_err());
}

#[tokio::test]
async fn a_writer_that_fails_ends_its_stream_with_the_error() {
    let link = linked();
    let (mut incoming, mut outgoing) = link.stream();
    outgoing.write(b"partial").await.unwrap();
    outgoing
        .end(Some("the session's machine left".into()))
        .await;
    assert_eq!(incoming.next().await.unwrap().unwrap(), b"partial");
    let error = incoming.next().await.unwrap_err().to_string();
    assert!(error.contains("machine left"), "{error}");
}

#[tokio::test]
async fn bytes_past_a_stream_s_credit_fail_the_link() {
    let link = linked();
    let (incoming, _outgoing) = link.stream();
    let past = Frame::Data {
        stream: incoming.number(),
        data: vec![0; STREAM_WINDOW as usize + 1],
        up: false,
        compressed: false,
    };
    assert!(link.opener.streams().take(&past).is_err());
}

/// Fill `channel`'s send queue behind a frame its writer holds half
/// written, once the other side, `theirs`, read the frame's first byte,
/// which shows the writer took it. Returns that byte.
async fn saturate(channel: &Channel, theirs: &mut tokio::io::DuplexStream) -> u8 {
    channel.sender().send(&bulky()).await.unwrap();
    let first = theirs.read_u8().await.unwrap();
    while channel.sender().try_send(&bulky()).is_ok() {}
    first
}

/// The data frame of `bytes` on the stream `stream`.
fn data(stream: u64, bytes: &[u8]) -> Frame {
    Frame::Data {
        stream,
        data: bytes.to_vec(),
        up: false,
        compressed: false,
    }
}

#[tokio::test]
async fn a_read_cancelled_while_the_link_is_saturated_loses_nothing() {
    let (ours, mut theirs) = tokio::io::duplex(64);
    let (read, write) = tokio::io::split(ours);
    let channel = Channel::stream(BufReader::new(read), write);
    let streams = super::Streams::new(channel.sender());
    let mut incoming = streams.open();
    let first = vec![1; STREAM_WINDOW as usize / 2];
    streams.take(&data(incoming.number(), &first)).unwrap();
    assert_eq!(incoming.next().await.unwrap().unwrap(), first);
    let second = vec![2; 10];
    streams.take(&data(incoming.number(), &second)).unwrap();
    // The read owes credit it cannot send yet; cancelled, it keeps both.
    saturate(&channel, &mut theirs).await;
    tokio::select! {
        biased;
        read = incoming.next() => panic!("read past a full queue: {read:?}"),
        () = tokio::task::yield_now() => {}
    }
    tokio::spawn(async move { tokio::io::copy(&mut theirs, &mut tokio::io::sink()).await });
    assert_eq!(incoming.next().await.unwrap().unwrap(), second);
}

#[tokio::test]
async fn a_reader_dropped_while_the_link_is_saturated_still_closes_its_stream() {
    let (ours, mut theirs) = tokio::io::duplex(64);
    let (read, write) = tokio::io::split(ours);
    let channel = Channel::stream(BufReader::new(read), write);
    let streams = super::Streams::new(channel.sender());
    let incoming = streams.open();
    let stream = incoming.number();
    let first = saturate(&channel, &mut theirs).await;
    drop(incoming);
    let mut length = [first, 0, 0, 0];
    theirs.read_exact(&mut length[1..]).await.unwrap();
    let mut rest = vec![0; u32::from_be_bytes(length) as usize];
    theirs.read_exact(&mut rest).await.unwrap();
    let (read, write) = tokio::io::split(theirs);
    let mut theirs = Channel::stream(BufReader::new(read), write);
    while let Some(frame) = theirs.receive::<Frame>().await.unwrap() {
        if matches!(frame, Frame::Close { stream: closed, up: false } if closed == stream) {
            return;
        }
    }
    panic!("the link ended without closing stream {stream}");
}
