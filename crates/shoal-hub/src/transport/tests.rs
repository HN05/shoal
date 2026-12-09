use shoal_protocol::hub::link::{Frame, Refusal, RefusalReason};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};

use super::{Channel, binary};
use crate::sealing::tests::linked;

/// A channel over a byte stream, and the stream's other end.
fn raw() -> (Channel, tokio::io::DuplexStream) {
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    let (read, write) = tokio::io::split(ours);
    (Channel::stream(BufReader::new(read), write), theirs)
}

/// Two channels, each the other's side of a byte stream.
pub(crate) fn pair() -> (Channel, Channel) {
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    let channel = |end| {
        let (read, write) = tokio::io::split(end);
        Channel::stream(BufReader::new(read), write)
    };
    (channel(ours), channel(theirs))
}

/// A frame the handshake sends.
fn welcome() -> Frame {
    Frame::Welcome {
        member: "m1".to_owned().into(),
        number: Default::default(),
        name: "desk".into(),
        hub: "hub".to_owned().into(),
    }
}

fn refused() -> Frame {
    Frame::Refused(Refusal {
        reason: RefusalReason::Version,
        message: "update".into(),
        version: None,
        challenge: None,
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
    channel.send(&welcome()).await.unwrap();
    channel.seal(keys).await.unwrap();
    channel.close_with(&refused()).await;
    let welcome: Frame = binary::decode(&read_binary(&mut theirs).await).unwrap();
    assert!(matches!(welcome, Frame::Welcome { .. }), "{welcome:?}");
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
    let welcome = theirs_keys
        .sending
        .seal(binary::encode(&welcome(), false).unwrap());
    write_binary(&mut theirs, &welcome).await;
    let frame = channel.expect::<Frame>().await.unwrap();
    assert!(matches!(frame, Frame::Welcome { .. }), "{frame:?}");
    assert!(channel.sealed_last());
    theirs.write_all(line.as_bytes()).await.unwrap();
    let error = format!("{:#}", channel.expect::<Frame>().await.unwrap_err());
    assert!(error.contains("unsealed"), "{error}");
}
