use tokio::io::AsyncWriteExt as _;

use super::{Framed, MAX_CARRIED, Payload, Wire as _, read_frame};

/// What `read_frame` takes from `bytes`, frame by frame, up to an error.
async fn frames(bytes: &[u8]) -> (Vec<Payload>, Option<String>) {
    let mut reader = bytes;
    let mut frames = Vec::new();
    loop {
        match read_frame(&mut reader, MAX_CARRIED).await {
            Ok(Some(frame)) => frames.push(frame),
            Ok(None) => return (frames, None),
            Err(error) => return (frames, Some(format!("{error:#}"))),
        }
    }
}

fn described(frames: &[Payload]) -> Vec<String> {
    (frames.iter())
        .map(|frame| match frame {
            Payload::Text(text) => format!("text {text}"),
            Payload::Binary(bytes) => format!("binary {bytes:?}"),
        })
        .collect()
}

#[tokio::test]
async fn text_and_binary_frames_read_back_as_written() {
    let mut wire = Framed(Vec::new());
    wire.write(Payload::Text("{\"refused\":{}}".into()))
        .await
        .unwrap();
    wire.write(Payload::Binary(vec![b'{', 0, b'\n']))
        .await
        .unwrap();
    wire.write(Payload::Binary(Vec::new())).await.unwrap();
    let written = wire.0;
    assert_eq!(&written[..15], b"{\"refused\":{}}\n");
    assert_eq!(&written[15..22], &[0, 0, 0, 3, b'{', 0, b'\n']);
    let (frames, error) = frames(&written).await;
    assert_eq!(error, None);
    assert_eq!(
        described(&frames),
        ["text {\"refused\":{}}", "binary [123, 0, 10]", "binary []"]
    );
}

#[tokio::test]
async fn a_frame_cut_short_fails() {
    for cut in [&[0, 0, 0][..], &[0, 0, 0, 4, 1, 2], b"{\"refused\""] {
        let (frames, error) = frames(cut).await;
        assert!(frames.is_empty());
        let error = error.unwrap();
        assert!(error.contains("partway"), "{error}");
    }
}

#[tokio::test]
async fn a_length_past_the_limit_fails_before_its_bytes_come() {
    let mut bytes = Vec::new();
    let length = u32::try_from(MAX_CARRIED + 1).unwrap();
    bytes.write_all(&length.to_be_bytes()).await.unwrap();
    let (_, error) = frames(&bytes).await;
    let error = error.unwrap();
    assert!(error.contains("exceeds"), "{error}");
}
