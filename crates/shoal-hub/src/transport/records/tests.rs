use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, BufReader, DuplexStream};

use super::{RECORD, Records};
use crate::{
    sealing::{Keys, tests::linked},
    transport::Channel,
};

/// Records sealed with `keys` over a byte stream, and the stream's other
/// end.
async fn records(keys: Keys) -> (Records, DuplexStream) {
    let (ours, theirs) = tokio::io::duplex(1 << 20);
    let (read, write) = tokio::io::split(ours);
    let mut channel = Channel::stream(BufReader::new(read), write);
    channel.seal(keys).await.unwrap();
    (channel.into_records().unwrap(), theirs)
}

/// Each length-prefixed frame `theirs` holds until it ends.
async fn frames(mut theirs: DuplexStream) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    while let Ok(length) = theirs.read_u32().await {
        let mut frame = vec![0; length as usize];
        theirs.read_exact(&mut frame).await.unwrap();
        frames.push(frame);
    }
    frames
}

#[tokio::test]
async fn a_write_goes_as_sealed_records_of_at_most_a_record_each() {
    let (ours, mut theirs) = linked();
    let (mut records, stream) = records(ours).await;
    let bytes: Vec<u8> = (0..RECORD * 2 + 10).map(|n| n as u8).collect();
    records.write_all(&bytes).await.unwrap();
    records.write_all(b"short").await.unwrap();
    records.flush().await.unwrap();
    records.shutdown().await.unwrap();
    let opened: Vec<Vec<u8>> = (frames(stream).await.into_iter())
        .map(|frame| theirs.receiving.open(frame).unwrap())
        .collect();
    let sizes: Vec<usize> = opened.iter().map(Vec::len).collect();
    assert_eq!(sizes, [RECORD, RECORD, 15]);
    assert_eq!(opened.concat(), [bytes, b"short".to_vec()].concat());
}

#[tokio::test]
async fn each_side_reads_what_the_other_wrote() {
    let (member, hub) = linked();
    let (ours, theirs) = tokio::io::duplex(1 << 20);
    let side = async |stream: DuplexStream, keys: Keys| {
        let (read, write) = tokio::io::split(stream);
        let mut channel = Channel::stream(BufReader::new(read), write);
        channel.seal(keys).await.unwrap();
        channel.into_records().unwrap()
    };
    let (mut member, mut hub) = (side(ours, member).await, side(theirs, hub).await);
    let bytes = vec![7; RECORD + 1];
    member.write_all(&bytes).await.unwrap();
    member.flush().await.unwrap();
    let mut read = vec![0; bytes.len()];
    hub.read_exact(&mut read).await.unwrap();
    assert_eq!(read, bytes);
}

#[tokio::test]
async fn a_frame_that_does_not_open_fails_the_stream() {
    let (ours, mut theirs) = linked();
    let (mut sealed_records, mut stream) = records(ours).await;
    let mut sealed = theirs.sending.seal(b"bytes".to_vec());
    sealed[0] ^= 1;
    stream.write_u32(sealed.len() as u32).await.unwrap();
    stream.write_all(&sealed).await.unwrap();
    let error = sealed_records.read(&mut [0; 8]).await.unwrap_err();
    assert!(error.to_string().contains("does not open"), "{error}");
}

#[tokio::test]
async fn an_unsealed_frame_fails_the_stream() {
    let (ours, _) = linked();
    let (mut sealed_records, mut stream) = records(ours).await;
    stream.write_all(b"{\"refused\":{}}\n").await.unwrap();
    let error = sealed_records.read(&mut [0; 8]).await.unwrap_err();
    assert!(error.to_string().contains("unsealed"), "{error}");
}
