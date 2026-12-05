use shoal_protocol::hub::link::{Call, Reply};
use tokio::io::{AsyncWriteExt as _, DuplexStream};

use super::{CHUNK, COMPRESSED, Chunk, Frame, MESSAGE, Message, Reader, Writer};
use crate::compression::{self, Kind};

/// A writer and a reader of one stream over memory.
fn pipe() -> (Writer<DuplexStream>, Reader<DuplexStream>) {
    let (ours, theirs) = tokio::io::duplex(1 << 20);
    (Writer::new(ours), Reader::new(theirs))
}

fn dropped() -> String {
    "dropped".into()
}

#[tokio::test]
async fn each_kind_of_frame_reads_back_as_written() {
    let (mut writer, mut reader) = pipe();
    let message = Reply::Failed {
        message: "the session's machine left. ".repeat(40),
    };
    let message = Message::of(&message).unwrap();
    assert!(message.compressed, "a long repeated message compresses");
    writer.message(&message).await.unwrap();
    writer
        .message(&Message::of(&Call::Ping).unwrap())
        .await
        .unwrap();
    writer.chunk(&Chunk::of(&[7; 1000])).await.unwrap();
    writer.chunk(&Chunk::of(b"short")).await.unwrap();
    writer.end(Some("lost")).await.unwrap();
    writer.end(None).await.unwrap();

    let reply = reader.message::<Reply>(dropped).await.unwrap();
    assert!(matches!(reply, Reply::Failed { message } if message.len() > 1000));
    let ping = reader.message::<Call>(dropped).await.unwrap();
    assert!(matches!(ping, Call::Ping), "{ping:?}");
    for expected in [vec![7; 1000], b"short".to_vec()] {
        let Frame::Chunk(chunk) = reader.next(dropped).await.unwrap() else {
            panic!("not a chunk");
        };
        assert_eq!(chunk.open().unwrap(), expected);
    }
    let mut read = Vec::new();
    for _ in 0..2 {
        let Frame::End(error) = reader.next(dropped).await.unwrap() else {
            panic!("not an end");
        };
        read.push(error);
    }
    assert_eq!(read, [Some("lost".to_owned()), None]);
}

#[tokio::test]
async fn a_stream_that_stops_before_its_end_fails_as_dropped() {
    let (mut writer, mut reader) = pipe();
    writer.chunk(&Chunk::of(b"partial")).await.unwrap();
    drop(writer);
    assert!(matches!(reader.next(dropped).await, Ok(Frame::Chunk(_))));
    let error = reader.next(dropped).await.err().unwrap().to_string();
    assert_eq!(error, "dropped");
}

/// The header of a frame of `length` bytes of the kind `kind`.
fn header(length: usize, kind: u8) -> Vec<u8> {
    [&(length as u32).to_be_bytes()[..], &[kind]].concat()
}

#[tokio::test]
async fn a_frame_past_its_kind_s_limit_is_refused_before_its_bytes_come() {
    for (length, kind) in [(MESSAGE + 1, 0), (CHUNK + 1, 1), (CHUNK + 1, 2)] {
        let (mut ours, theirs) = tokio::io::duplex(64);
        ours.write_all(&header(length, kind)).await.unwrap();
        let error = Reader::new(theirs).next(dropped).await.err().unwrap();
        assert!(error.to_string().contains("past the"), "{error}");
    }
}

#[tokio::test]
async fn a_chunk_that_decompresses_past_its_limit_is_refused() {
    let compressed = compression::compress(&vec![0; CHUNK + 1], Kind::Chunk).unwrap();
    let (mut ours, theirs) = tokio::io::duplex(1 << 16);
    ours.write_all(&header(compressed.len(), 1 | COMPRESSED))
        .await
        .unwrap();
    ours.write_all(&compressed).await.unwrap();
    let Frame::Chunk(chunk) = Reader::new(theirs).next(dropped).await.unwrap() else {
        panic!("not a chunk");
    };
    let error = chunk.open().unwrap_err().to_string();
    assert!(error.contains("past the"), "{error}");
}

#[tokio::test]
async fn a_frame_of_an_unknown_kind_is_refused() {
    let (mut ours, theirs) = tokio::io::duplex(64);
    ours.write_all(&header(0, 3)).await.unwrap();
    let error = Reader::new(theirs).next(dropped).await.err().unwrap();
    assert!(error.to_string().contains("unknown kind 3"), "{error}");
}

#[tokio::test]
async fn a_read_cancelled_partway_through_a_frame_goes_on_where_it_stopped() {
    let (mut ours, theirs) = tokio::io::duplex(1 << 16);
    let mut reader = Reader::new(theirs);
    let bytes = vec![9; 300];
    let mut frame = header(bytes.len(), 1);
    frame.extend(&bytes);
    let (first, rest) = frame.split_at(100);
    ours.write_all(first).await.unwrap();
    tokio::select! {
        biased;
        _ = reader.next(dropped) => panic!("read a frame that has yet to come whole"),
        () = tokio::task::yield_now() => {}
    }
    ours.write_all(rest).await.unwrap();
    let Frame::Chunk(chunk) = reader.next(dropped).await.unwrap() else {
        panic!("not a chunk");
    };
    assert_eq!(chunk.open().unwrap(), bytes);
}

#[test]
fn a_message_past_its_limit_is_refused_before_it_is_compressed() {
    // It would compress far below the limit.
    let encoded = vec![0; 1000];
    let error = Message::within(encoded.clone(), 999).err().unwrap();
    assert!(error.to_string().contains("past the 999"), "{error}");
    assert!(Message::within(encoded, 1000).unwrap().compressed);
}
