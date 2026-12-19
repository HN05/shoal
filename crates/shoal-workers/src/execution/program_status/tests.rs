use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use shoal_protocol::program_status::Waits;
use std::io::{Read as _, Write as _};

fn status(state: ProgramState, message: Option<&str>) -> ProgramStatus {
    ProgramStatus {
        state,
        title: "Fix login".into(),
        message: message.map(Into::into),
        source: StatusSource::ShoalRecords,
    }
}

/// The pairs of `sequence`, each base64 text decoded.
fn decoded(sequence: &[u8]) -> Vec<(String, String)> {
    let text = std::str::from_utf8(sequence).unwrap();
    let body = (text.strip_prefix("\x1b]7501;"))
        .and_then(|body| body.strip_suffix("\x1b\\"))
        .unwrap_or_else(|| panic!("not a report: {text:?}"));
    (body.split(':'))
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap();
            let value = match key {
                "title" | "msg" => String::from_utf8(STANDARD.decode(value).unwrap()).unwrap(),
                _ => value.to_owned(),
            };
            (key.to_owned(), value)
        })
        .collect()
}

fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    (pairs.iter())
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

#[test]
fn a_report_names_shoals_record_with_its_title_and_kind() {
    let blocked = status(
        ProgramState::Blocked {
            kind: Waits::Question,
        },
        Some("3.1: Which\ndatabase?"),
    );
    assert_eq!(
        decoded(&sequence::sequence(&blocked)),
        pairs(&[
            ("state", "blocked"),
            ("id", "shoal"),
            ("app", "shoal"),
            ("title", "Fix login"),
            ("kind", "question"),
            ("msg", "3.1: Which database?"),
        ])
    );
    let working = status(ProgramState::Working { progress: Some(40) }, None);
    assert_eq!(
        decoded(&sequence::sequence(&working)),
        pairs(&[
            ("state", "working"),
            ("id", "shoal"),
            ("app", "shoal"),
            ("title", "Fix login"),
            ("progress", "40"),
        ])
    );
    assert_eq!(
        sequence::sequence(&status(ProgramState::Clear, None)),
        b"\x1b]7501;state=clear:id=shoal\x1b\\"
    );
}

#[test]
fn a_long_message_is_cut_on_a_character_boundary() {
    let long = "é".repeat(1500);
    let report = decoded(&sequence::sequence(&status(
        ProgramState::Done,
        Some(&long),
    )));
    let (_, message) = report.iter().find(|(key, _)| key == "msg").unwrap();
    assert_eq!(message.len(), 2048);
    assert!(long.starts_with(message.as_str()));
}

#[test]
fn a_failed_exit_reports_its_code_or_signal() {
    let done = status(ProgramState::Done, Some("Ready for review"));
    let failed = exit_report(&done, 2).unwrap();
    assert_eq!(failed.state, ProgramState::Error);
    let message = failed.message.unwrap();
    assert!(message.contains("code 2"), "{message}");
    let killed = exit_report(&done, 128 + rustix::process::Signal::KILL.as_raw()).unwrap();
    let message = killed.message.unwrap();
    assert!(message.contains("signal 9"), "{message}");
}

#[test]
fn a_clean_exit_clears_the_turn_and_keeps_shoals_own_report() {
    let turn = ProgramStatus {
        source: StatusSource::AgentHooksTurn,
        ..status(ProgramState::Working { progress: None }, None)
    };
    assert_eq!(exit_report(&turn, 0).unwrap().state, ProgramState::Clear);
    let done = status(ProgramState::Done, Some("Ready for review"));
    assert_eq!(exit_report(&done, 0), None);
}

/// What Rex 1.0.1 answers to the query.
const REX_PROTOCOL_REPLY: &[u8] =
    b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";
const REX_ATTRIBUTES_REPLY: &[u8] = b"\x1b[?62;22c";

/// Query a terminal that answers the query with `replies`, written once
/// the query arrived.
fn queried(replies: &[&[u8]]) -> bool {
    let (device, mut controller) = crate::execution::tests::terminal::pair();
    let querying = std::thread::spawn(move || {
        // A hang guard: every reply ends with the attributes reply.
        query::reads_protocol(&device, query::LONGEST_LIMIT)
    });
    await_query(&mut controller);
    for reply in replies {
        controller.write_all(reply).unwrap();
    }
    querying.join().unwrap()
}

/// Read from `controller` until the query's last request arrives.
fn await_query(controller: &mut std::fs::File) {
    let mut query = [0; 64];
    let mut read = 0;
    while !query[..read].ends_with(b"\x1b[c") {
        read += controller.read(&mut query[read..]).unwrap();
    }
}

/// What `device` holds that nobody read, which its next reader would get.
fn unread(device: &std::fs::File) -> Vec<u8> {
    let mut settings = rustix::termios::tcgetattr(device).unwrap();
    (settings.local_modes).remove(rustix::termios::LocalModes::ICANON);
    settings.special_codes[rustix::termios::SpecialCodeIndex::VMIN] = 0;
    settings.special_codes[rustix::termios::SpecialCodeIndex::VTIME] = 0;
    rustix::termios::tcsetattr(device, rustix::termios::OptionalActions::Now, &settings).unwrap();
    let mut unread = Vec::new();
    let mut read = [0; 256];
    loop {
        match (&*device).read(&mut read).unwrap() {
            0 => return unread,
            count => unread.extend_from_slice(&read[..count]),
        }
    }
}

#[test]
fn a_terminal_that_answers_the_query_reads_the_protocol() {
    assert!(queried(&[REX_PROTOCOL_REPLY, REX_ATTRIBUTES_REPLY]));
}

#[test]
fn a_terminal_that_answers_only_the_attributes_request_does_not() {
    assert!(!queried(&[b"typed", b"\x1b[?1;2c"]));
}

#[test]
fn replies_after_a_pause_are_read_before_the_agent_starts() {
    let (device, mut controller) = crate::execution::tests::terminal::pair();
    let querying = std::thread::spawn(move || {
        let reads = query::reads_protocol(&device, query::LONGEST_LIMIT);
        (reads, device)
    });
    await_query(&mut controller);
    for reply in [REX_PROTOCOL_REPLY, REX_ATTRIBUTES_REPLY] {
        std::thread::sleep(Duration::from_millis(300));
        controller.write_all(reply).unwrap();
    }
    let (reads, device) = querying.join().unwrap();
    assert!(reads);
    assert_eq!(String::from_utf8_lossy(&unread(&device)), "");
}

#[test]
fn a_terminal_that_answers_neither_request_does_not() {
    let (device, _controller) = crate::execution::tests::terminal::pair();
    assert!(!query::reads_protocol(&device, Duration::ZERO));
}

#[tokio::test]
async fn the_writer_writes_the_latest_report_and_says_when() {
    let (device, mut controller) = crate::execution::tests::terminal::pair();
    let writer = writer::Writer::start(device);
    writer.queue(b"first".to_vec());
    let latest = writer.queue(b"latest".to_vec());
    tokio::time::timeout(Duration::from_secs(60), latest.wait())
        .await
        .expect("the wait has its own limit");
    let mut read = Vec::new();
    while !read.ends_with(b"latest") {
        let mut chunk = [0; 64];
        let count = controller.read(&mut chunk).unwrap();
        read.extend_from_slice(&chunk[..count]);
    }
}
