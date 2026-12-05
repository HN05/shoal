use super::*;
use crate::connection::ProtocolMismatch;
use crate::protocol::{Body, ErrorCode, ExecutionEvent, Request, VERSION};

fn finished(exit_code: i32) -> ExecutionEvent {
    ExecutionEvent::Finished {
        exit_code,
        error: None,
        memory: None,
    }
}

#[test]
fn frame_pages_split_long_listings_in_order() {
    assert_eq!(
        frame_pages(Vec::<String>::new()).unwrap(),
        [Vec::<String>::new()]
    );
    let items: Vec<String> = (0..300).map(|n| format!("{n:0>500}")).collect();
    let pages = frame_pages(items.clone()).unwrap();
    assert!(pages.len() > 1);
    for page in &pages {
        assert!(frame(page).unwrap().len() < MAX_FRAME - 512);
    }
    assert_eq!(pages.concat(), items);
}

#[test]
fn text_pieces_fit_frames_and_keep_characters_whole() {
    assert!(text_pieces("").is_empty());
    // Multibyte characters straddle piece ends.
    let text = format!("{}{}", "x".repeat(MAX_FRAME), "é".repeat(MAX_FRAME));
    let pieces = text_pieces(&text);
    for page in frame_pages(pieces.clone()).unwrap() {
        assert!(frame(&page).unwrap().len() < MAX_FRAME - 512);
    }
    assert_eq!(pieces.concat(), text);
}

/// A relay that reads a piece as JSON carries each byte as a number, which
/// still fits a frame once written again.
#[test]
fn byte_pieces_fit_frames_even_as_numbers() {
    let bytes = vec![0xff; 3 * MAX_FRAME];
    let pieces = byte_pieces(&bytes);
    for piece in &pieces {
        let response = Response::new(1, Body::Piece(piece.clone()));
        let relayed = serde_json::to_value(&response).unwrap();
        assert!(frame(&relayed).is_ok(), "a {}-byte piece", piece.len());
    }
    assert_eq!(pieces.concat(), bytes);
}

#[tokio::test]
async fn reads_take_one_frame_each_and_leave_the_next() {
    let mut wire = Vec::new();
    write(&mut wire, &finished(7)).await.unwrap();
    write(&mut wire, &finished(8)).await.unwrap();
    let mut reader = wire.as_slice();
    for expected in [7, 8] {
        let event: ExecutionEvent = read(&mut reader).await.unwrap();
        assert!(
            matches!(event, ExecutionEvent::Finished { exit_code, .. } if exit_code == expected),
            "{event:?}"
        );
    }
    assert!(reader.is_empty());
}

#[tokio::test]
async fn a_frame_cut_off_by_a_closed_connection_reads_as_end_of_stream() {
    let whole = frame(&finished(7)).unwrap();
    for sent in [&b""[..], &whole[..2], &whole[..whole.len() - 1]] {
        let error = read::<ExecutionEvent>(&mut &sent[..]).await.unwrap_err();
        let error = error.downcast_ref::<std::io::Error>().unwrap();
        assert_eq!(error.kind(), std::io::ErrorKind::UnexpectedEof);
    }
}

#[tokio::test]
async fn a_frame_longer_than_the_limit_is_refused_before_it_is_read() {
    let length = u32::try_from(MAX_FRAME).unwrap().to_be_bytes();
    let error = read::<ExecutionEvent>(&mut &length[..]).await.unwrap_err();
    let message = error.to_string();
    assert!(message.contains("exceeds"), "{message}");
    let too_large = "x".repeat(MAX_FRAME);
    let error = write(&mut Vec::new(), &too_large).await.unwrap_err();
    assert!(error.is::<FrameTooLarge>(), "{error:#}");
}

/// A daemon of an earlier release answers in JSON, which reads as the
/// mismatch it states.
#[tokio::test]
async fn a_reply_in_json_is_an_earlier_daemons_mismatch() {
    let refusal = |code| {
        let body = Body::error(code, "the daemon speaks protocol 1");
        let mut line = serde_json::to_vec(&Response::new(0, body)).unwrap();
        line.push(b'\n');
        line
    };
    for (code, updating) in [
        (ErrorCode::InvalidRequest, false),
        (ErrorCode::Updating, true),
    ] {
        let line = refusal(code);
        let error = read::<Response>(&mut line.as_slice()).await.unwrap_err();
        let mismatch = error.downcast_ref::<ProtocolMismatch>().unwrap();
        assert_eq!((mismatch.daemon, mismatch.updating), (VERSION, updating));

        let mut buffer = FrameBuffer::default();
        buffer.extend(&line[..line.len() - 1]);
        assert!(buffer.take().unwrap().is_none(), "the line is unfinished");
        buffer.extend(b"\n");
        let error = buffer.take().unwrap_err();
        assert!(error.is::<ProtocolMismatch>(), "{error:#}");
    }
}

/// A connection's opening says how it is encoded, and leaves what follows
/// it on the stream.
#[tokio::test]
async fn an_opening_reads_in_the_encoding_its_first_byte_shows() {
    let request = Request::new(crate::protocol::DaemonMethod::Status);
    let mut packed = frame(&request).unwrap();
    let mut json = serde_json::to_vec(&request).unwrap();
    json.push(b'\n');
    for (wire, encoding) in [
        (&mut packed, Encoding::MessagePack),
        (&mut json, Encoding::Json),
    ] {
        wire.extend(b"next");
        let mut reader = wire.as_slice();
        let (read, payload) = read_opening(&mut reader).await.unwrap();
        assert_eq!(read, encoding);
        let decoded: Request = encoding.decode(&payload).unwrap();
        assert_eq!(decoded.id, request.id);
        assert_eq!(reader, b"next");
    }
}

/// A reply to a hub link's opening is a line of JSON, which a member of
/// any release reads.
#[tokio::test]
async fn a_reply_in_json_is_one_line() {
    let mut wire = Vec::new();
    Encoding::Json.write(&mut wire, &finished(3)).await.unwrap();
    let (line, rest) = wire.split_at(wire.len() - 1);
    assert_eq!(rest, b"\n");
    let event: ExecutionEvent = Encoding::Json.decode(line).unwrap();
    assert!(
        matches!(event, ExecutionEvent::Finished { exit_code: 3, .. }),
        "{event:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_response_read_cancelled_partway_keeps_what_it_read() {
    use std::time::Duration;
    let (mut writer, reader) = tokio::io::duplex(4 * MAX_FRAME);
    let mut responses = Responses::new(reader);
    let entries: Vec<String> = (0..4000).map(|n| format!("{n:>40}")).collect();
    let mut wire = Vec::new();
    for frame in Response::new(7, Body::ApiResponse(entries.clone()))
        .frames()
        .unwrap()
    {
        write(&mut wire, &frame).await.unwrap();
    }
    // Cancel once partway through the first page, and once after it, partway
    // through the next.
    let first_page = 4 + u32::from_be_bytes(*wire.first_chunk().unwrap()) as usize;
    for end in [first_page / 2, first_page] {
        writer.write_all(&wire[..end]).await.unwrap();
        wire.drain(..end);
        let cancelled = tokio::time::timeout(Duration::from_secs(1), responses.next()).await;
        assert!(cancelled.is_err(), "the response is unfinished");
    }
    writer.write_all(&wire).await.unwrap();
    let response = responses.next().await.unwrap();
    assert_eq!(Vec::<String>::try_from(response.body).unwrap(), entries);
}
