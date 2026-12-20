use super::*;

fn read_back<F: AttachFrame + Clone>(frames: &[F]) -> Vec<F> {
    let mut codec = AttachCodec::<F>::default();
    let mut bytes = BytesMut::new();
    for frame in frames {
        codec.encode(frame.clone(), &mut bytes).unwrap();
    }
    let mut read = Vec::new();
    while let Some(frame) = codec.decode_eof(&mut bytes).unwrap() {
        read.push(frame);
    }
    read
}

#[test]
fn frames_from_the_viewer_read_back_as_written() {
    let frames = [
        ToSession::Keys(b"ls\r".to_vec()),
        ToSession::Resize(TerminalSize {
            rows: 50,
            columns: 300,
        }),
        ToSession::Keys(Vec::new()),
        ToSession::PasteFile(42),
    ];
    assert_eq!(read_back(&frames), frames);
}

#[test]
fn frames_from_the_session_read_back_as_written() {
    let frames = [
        FromSession::Session(ChosenSession {
            name: "shoal-7".into(),
            place: Origin::created(HostName::Zmx, "shoal-7".into()),
        }),
        FromSession::Screen(vec![0x1b, b'[', b'H']),
        FromSession::Conversation,
        FromSession::Left(true),
        FromSession::Left(false),
        FromSession::Exited(-2),
    ];
    assert_eq!(read_back(&frames), frames);
}

#[test]
fn a_frame_fed_in_pieces_decodes_once_whole() {
    let mut codec = AttachCodec::<FromSession>::default();
    let mut encoded = BytesMut::new();
    let frame = FromSession::Screen(b"abc".to_vec());
    codec.encode(frame.clone(), &mut encoded).unwrap();
    let mut buffer = BytesMut::new();
    for (fed, byte) in encoded.iter().enumerate() {
        assert_eq!(codec.decode(&mut buffer).unwrap(), None, "{fed} bytes");
        buffer.put_u8(*byte);
    }
    assert_eq!(codec.decode(&mut buffer).unwrap(), Some(frame));
    assert!(buffer.is_empty(), "{buffer:?}");
}

#[test]
fn a_frame_cut_short_is_an_error_and_one_too_long_is_refused() {
    let mut codec = AttachCodec::<FromSession>::default();
    let mut cut = BytesMut::new();
    codec
        .encode(FromSession::Screen(b"abc".to_vec()), &mut cut)
        .unwrap();
    cut.truncate(6);
    assert!(codec.decode_eof(&mut cut).is_err());

    let mut long = BytesMut::new();
    long.put_u8(SCREEN);
    long.put_u32(MAX_FRAME as u32 + 1);
    assert!(codec.decode(&mut long).is_err());
    let screen = FromSession::Screen(vec![0; MAX_FRAME + 1]);
    assert!(codec.encode(screen, &mut BytesMut::new()).is_err());
}

#[test]
fn a_tag_the_other_side_sends_is_refused() {
    let mut keys = BytesMut::new();
    let frame = ToSession::Keys(b"q".to_vec());
    AttachCodec::default().encode(frame, &mut keys).unwrap();
    let decoded = AttachCodec::<FromSession>::default().decode(&mut keys);
    assert!(decoded.is_err(), "{decoded:?}");
}

#[test]
fn an_attach_reports_the_session_it_chose_and_whether_it_left_it_open() {
    let chosen = AttachReport::Chosen(ChosenSession {
        name: "shoal-7".into(),
        place: Origin::created(HostName::Zmx, "shoal-7".into()),
    });
    let left = AttachReport::Left { open: true };
    for report in [chosen, AttachReport::Conversation, left] {
        let line = serde_json::to_string(&report).unwrap();
        assert_eq!(serde_json::from_str::<AttachReport>(&line).unwrap(), report);
    }
    let left = serde_json::to_value(AttachReport::Left { open: false }).unwrap();
    assert_eq!(left, serde_json::json!({"left": {"open": false}}));
}

#[test]
fn a_viewer_s_terminal_is_written_beside_its_session() {
    let viewer = Viewer {
        session: Some("shoal-7".into()),
        again: None,
        started: None,
        terminal: Terminal {
            size: Some(TerminalSize {
                rows: 24,
                columns: 80,
            }),
            term: Some("xterm-ghostty".into()),
            apps: Vec::new(),
        },
    };
    let json = serde_json::to_value(&viewer).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "session": "shoal-7",
            "size": {"rows": 24, "columns": 80},
            "term": "xterm-ghostty",
        })
    );
    assert_eq!(serde_json::from_value::<Viewer>(json).unwrap(), viewer);
}

#[test]
fn a_viewer_that_follows_a_start_carries_the_entry_it_follows() {
    let entry: crate::model::QueueEntry = serde_json::from_value(serde_json::json!({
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
    .unwrap();
    let viewer = Viewer {
        started: Some(Box::new(entry)),
        ..Viewer::default()
    };
    let json = serde_json::to_value(&viewer).unwrap();
    assert_eq!(json["started"]["id"], "q1");
    assert_eq!(serde_json::from_value::<Viewer>(json).unwrap(), viewer);
}
