use shoal_protocol::hub::link::{Frame, Refusal, RefusalReason};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};

use super::{Channel, QUEUED, Sender, binary};
use crate::sealing::tests::linked;

/// A channel whose other side never reads, with its queue filled behind a
/// write that cannot finish; the other side's end comes along to stay open.
fn stalled() -> (Channel, Sender, tokio::io::DuplexStream) {
    let (ours, theirs) = tokio::io::duplex(64);
    let (read, write) = tokio::io::split(ours);
    let channel = Channel::stream(BufReader::new(read), write);
    let sender = channel.sender();
    let frame = bulky();
    for _ in 0..=QUEUED {
        let _ = sender.try_send(&frame);
    }
    (channel, sender, theirs)
}

/// A frame larger than the byte stream holds, which goes uncompressed.
pub(crate) fn bulky() -> Frame {
    Frame::Data {
        stream: 0,
        data: vec![b'x'; 4096],
        up: false,
        compressed: false,
    }
}

#[tokio::test(start_paused = true)]
async fn a_loop_never_waits_on_a_peer_that_stopped_reading() {
    let (_channel, sender, _theirs) = stalled();
    assert!(sender.try_send(&Frame::Ping).is_err());
}

#[tokio::test(start_paused = true)]
async fn a_written_send_gives_up_on_a_peer_that_stopped_reading() {
    let (_channel, sender, _theirs) = stalled();
    assert!(sender.send_written(&Frame::Pong).await.is_err());
}

/// A channel over a byte stream, and the stream's other end.
fn raw() -> (Channel, tokio::io::DuplexStream) {
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    let (read, write) = tokio::io::split(ours);
    (Channel::stream(BufReader::new(read), write), theirs)
}

fn refused() -> Frame {
    Frame::Refused(Refusal {
        reason: RefusalReason::Version,
        message: "update".into(),
        version: None,
    })
}

/// The next length-prefixed frame on `theirs`.
async fn read_binary(theirs: &mut tokio::io::DuplexStream) -> Vec<u8> {
    let length = theirs.read_u32().await.unwrap();
    let mut bytes = vec![0; length as usize];
    theirs.read_exact(&mut bytes).await.unwrap();
    bytes
}

async fn write_binary(theirs: &mut tokio::io::DuplexStream, bytes: &[u8]) {
    theirs.write_u32(bytes.len() as u32).await.unwrap();
    theirs.write_all(bytes).await.unwrap();
}

#[tokio::test]
async fn a_refusal_before_sealing_goes_as_a_json_line_any_release_reads() {
    let (channel, theirs) = raw();
    channel.close_with(&refused()).await;
    let mut line = String::new();
    BufReader::new(theirs).read_line(&mut line).await.unwrap();
    assert_eq!(line, serde_json::to_string(&refused()).unwrap() + "\n");
}

#[tokio::test]
async fn once_sealed_every_frame_goes_sealed_as_a_binary_frame() {
    let (keys, mut theirs_keys) = linked();
    let (mut channel, mut theirs) = raw();
    channel.send(&Frame::Ping).await.unwrap();
    channel.seal(keys).await.unwrap();
    channel.close_with(&refused()).await;
    let ping: Frame = binary::decode(&read_binary(&mut theirs).await).unwrap();
    assert!(matches!(ping, Frame::Ping), "{ping:?}");
    let opened = theirs_keys
        .receiving
        .open(read_binary(&mut theirs).await)
        .unwrap();
    let refusal: Frame = binary::decode(&opened).unwrap();
    assert!(matches!(refusal, Frame::Refused(_)), "{refusal:?}");
}

#[tokio::test]
async fn a_sealed_channel_takes_an_unsealed_refusal_only_before_its_first_sealed_frame() {
    let (keys, mut theirs_keys) = linked();
    let (mut channel, mut theirs) = raw();
    channel.seal(keys).await.unwrap();
    let line = serde_json::to_string(&refused()).unwrap() + "\n";
    theirs.write_all(line.as_bytes()).await.unwrap();
    let frame = channel.expect::<Frame>().await.unwrap();
    assert!(matches!(frame, Frame::Refused(_)), "{frame:?}");
    assert!(!channel.sealed_last());
    let ping = theirs_keys
        .sending
        .seal(binary::encode(&Frame::Ping, false).unwrap());
    write_binary(&mut theirs, &ping).await;
    let frame = channel.expect::<Frame>().await.unwrap();
    assert!(matches!(frame, Frame::Ping), "{frame:?}");
    assert!(channel.sealed_last());
    theirs.write_all(line.as_bytes()).await.unwrap();
    let error = format!("{:#}", channel.expect::<Frame>().await.unwrap_err());
    assert!(error.contains("unsealed"), "{error}");
}
