use std::fs;

use agent_sessions::{Codex, Page, Session};

use super::read_page;
use crate::spaces::following::rollouts;

#[test]
fn a_page_reads_its_records_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("r.jsonl");
    rollouts::write(&path, 600);
    let identity = rollouts::identity(&path);

    let page = read_page(
        &path,
        "r.jsonl".as_ref(),
        &identity,
        Page(1),
        Session::new(Codex::default()),
    )
    .unwrap();

    assert_eq!(page.records, 263_000..525_000);
    assert_eq!(page.events.len(), 262);
    let ends = [&page.events[0], &page.events[261]].map(rollouts::message);
    assert_eq!(
        ends,
        [(524_000, "000524".into()), (263_000, "000263".into())]
    );
}

#[test]
fn a_page_of_a_file_written_anew_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("r.jsonl");
    let kept = dir.path().join("kept.jsonl");
    rollouts::write(&path, 600);
    let read = rollouts::identity(&path);
    // Kept, so the rewritten file cannot take its inode.
    fs::rename(&path, &kept).unwrap();
    rollouts::write(&path, 600);

    let page = read_page(
        &path,
        "r.jsonl".as_ref(),
        &read,
        Page(0),
        Session::new(Codex::default()),
    );

    let refused = format!("{:#}", page.unwrap_err());
    assert!(refused.contains("written anew"), "{refused}");
}

#[test]
fn a_page_of_a_file_written_again_in_place_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("r.jsonl");
    rollouts::write(&path, 600);
    let read = rollouts::identity(&path);
    let inode = std::os::unix::fs::MetadataExt::ino(&fs::metadata(&path).unwrap());
    // Truncated and written again, as its tool may rewrite a file.
    fs::write(&path, "{\"type\":\"session_meta\",\"payload\":{}}\n").unwrap();

    let page = read_page(
        &path,
        "r.jsonl".as_ref(),
        &read,
        Page(0),
        Session::new(Codex::default()),
    );

    let kept = std::os::unix::fs::MetadataExt::ino(&fs::metadata(&path).unwrap());
    assert_eq!(kept, inode, "the file keeps its inode");
    let refused = format!("{:#}", page.unwrap_err());
    assert!(refused.contains("written anew"), "{refused}");
}

#[test]
fn a_page_tells_no_total_the_page_before_told() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("r.jsonl");
    let count = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":5},"last_token_usage":{"input_tokens":5}}}}"#;
    // After a quiet record, the report starts in page 0, and its copy in
    // page 1.
    rollouts::write(&path, 262);
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    std::io::Write::write_all(&mut file, format!("{FILLER}{count}\n{count}\n").as_bytes()).unwrap();
    let identity = rollouts::identity(&path);

    let page = read_page(
        &path,
        "r.jsonl".as_ref(),
        &identity,
        Page(1),
        Session::new(Codex::default()),
    )
    .unwrap();

    let copy = 262_000 + FILLER.len() as u64 + count.len() as u64 + 1;
    assert_eq!(page.records.start, copy, "the copy starts page 1");
    assert!(page.events.is_empty(), "{:?}", page.events);
}

/// A record that makes no event, which moves the next records along.
const FILLER: &str = "{\"type\":\"turn_context\"}\n";
