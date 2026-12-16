use tokio::io::{AsyncWriteExt, BufReader};

use super::*;

fn framed(body: &str) -> Vec<u8> {
    format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
}

async fn read_all(input: &[u8]) -> Vec<Result<Option<Vec<u8>>, String>> {
    let mut reader = BufReader::new(input);
    let mut frames = Vec::new();
    loop {
        let frame = read_frame(&mut reader)
            .await
            .map_err(|error| error.to_string());
        let done = !matches!(frame, Ok(Some(_)));
        frames.push(frame);
        if done {
            return frames;
        }
    }
}

#[tokio::test]
async fn reads_messages_split_across_reads() {
    let (mut writer, reader) = tokio::io::duplex(1);
    let input = [framed(r#"{"text":"héllo ✓"}"#), framed("{}")].concat();
    let writing = tokio::spawn(async move { writer.write_all(&input).await });
    let mut reader = BufReader::with_capacity(1, reader);

    let first = read_frame(&mut reader).await.unwrap().unwrap();
    let second = read_frame(&mut reader).await.unwrap().unwrap();
    writing.await.unwrap().unwrap();

    assert_eq!(String::from_utf8(first).unwrap(), r#"{"text":"héllo ✓"}"#);
    assert_eq!(second, b"{}");
    assert!(read_frame(&mut reader).await.unwrap().is_none());
}

#[tokio::test]
async fn reads_several_messages_from_one_read() {
    let input = [framed("[1]"), framed("[2]"), framed("[3]")].concat();

    let frames = read_all(&input).await;

    let bodies: Vec<_> = frames.into_iter().map(Result::unwrap).collect();
    assert_eq!(
        bodies,
        [
            Some(b"[1]".to_vec()),
            Some(b"[2]".to_vec()),
            Some(b"[3]".to_vec()),
            None
        ]
    );
}

#[tokio::test]
async fn reads_other_headers_and_any_case() {
    let input =
        b"content-length: 2\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n{}";

    let frames = read_all(input).await;

    assert_eq!(frames[0], Ok(Some(b"{}".to_vec())));
}

#[tokio::test]
async fn refuses_malformed_headers() {
    let cases: [&[u8]; 4] = [
        b"Content-Type: application/json\r\n\r\n{}",
        b"Content-Length 2\r\n\r\n{}",
        b"Content-Length: 2\n\n{}",
        b"Content-Length: two\r\n\r\n{}",
    ];
    for input in cases {
        let error = read_frame(&mut BufReader::new(input)).await.unwrap_err();

        assert!(
            matches!(error, FrameError::Malformed(_)),
            "{}: {error}",
            String::from_utf8_lossy(input)
        );
    }
}

#[tokio::test]
async fn refuses_an_oversized_body_before_reading_it() {
    let input = format!("Content-Length: {}\r\n\r\n", MAX_BODY_BYTES + 1);

    let error = read_frame(&mut BufReader::new(input.as_bytes()))
        .await
        .unwrap_err();

    assert!(matches!(error, FrameError::TooLarge { .. }), "{error}");
}

#[tokio::test]
async fn refuses_an_oversized_header() {
    let input = format!("X-Padding: {}\r\n", "a".repeat(MAX_HEADER_BYTES));

    let error = read_frame(&mut BufReader::new(input.as_bytes()))
        .await
        .unwrap_err();

    assert!(matches!(error, FrameError::Malformed(_)), "{error}");
}

#[tokio::test]
async fn reports_input_that_ends_inside_a_message() {
    let cases: [&[u8]; 3] = [
        b"Content-Length: 10\r\n\r\n{}",
        b"Content-Length: 2\r\n",
        b"Content-Len",
    ];
    for input in cases {
        let error = read_frame(&mut BufReader::new(input)).await.unwrap_err();

        assert!(
            matches!(error, FrameError::Truncated),
            "{}: {error}",
            String::from_utf8_lossy(input)
        );
    }
}

#[tokio::test]
async fn writes_the_body_length_in_bytes() {
    let mut written = Vec::new();

    write_frame(&mut written, "é".as_bytes()).await.unwrap();

    assert_eq!(written, "Content-Length: 2\r\n\r\né".as_bytes());
}
