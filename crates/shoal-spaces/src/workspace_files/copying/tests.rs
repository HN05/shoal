use super::*;
use tokio::io::AsyncWriteExt as _;

/// What `receive_whole` makes of `sent` from a sender that then ends its
/// side, as an interrupted one does, for a file of `bytes`.
async fn received(sent: &[u8], bytes: u64) -> (Result<()>, tempfile::TempDir) {
    let directory = tempfile::tempdir().unwrap();
    let (mut sender, mut receiver) = UnixStream::pair().unwrap();
    sender.write_all(sent).await.unwrap();
    drop(sender);
    let path = directory.path().join("results.md");
    (receive_whole(&mut receiver, &path, bytes).await, directory)
}

#[tokio::test]
async fn a_file_that_came_whole_is_taken() {
    let (received, directory) = received(b"findings", 8).await;
    received.unwrap();
    let path = directory.path().join("results.md");
    assert_eq!(std::fs::read(path).unwrap(), b"findings");
}

#[tokio::test]
async fn a_file_cut_short_is_refused() {
    let (received, _directory) = received(b"find", 8).await;
    let error = format!("{:#}", received.unwrap_err());
    assert!(error.contains("4 of its 8 bytes"), "{error}");
}

fn received_from(record: i64) -> Received {
    Received {
        space: SpaceSelector::id(&"target".into()),
        name: "results.md".into(),
        bytes: 8,
        origin: Origin::Copied {
            source: "source".into(),
            record,
        },
        title: None,
        attached_by: Attacher::User,
    }
}

#[test]
fn staging_a_file_takes_what_a_crash_left_and_goes_when_dropped() {
    let state = tempfile::tempdir().unwrap();
    // What a receiving that a crash ended left.
    let left = Staged::prepare(state.path(), &received_from(1)).unwrap();
    std::fs::write(&left.path, b"find").unwrap();
    std::mem::forget(left);
    let staged = Staged::prepare(state.path(), &received_from(2)).unwrap();
    let received = state.path().join(RECEIVED);
    let source = received.join("source");
    let records: Vec<_> = (std::fs::read_dir(&source).unwrap())
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(records, ["2"]);
    assert_eq!(staged.path, source.join("2/results.md"));
    drop(staged);
    assert!(!source.join("2").exists());
}

#[test]
fn a_file_above_the_limit_is_refused_before_its_bytes_are_asked_for() {
    let mut received = received_from(1);
    received.bytes = MAX_FILE_BYTES + 1;
    let refused = format!("{:#}", received.check_size().unwrap_err());
    assert!(refused.contains("at most 100 MiB"), "{refused}");
    received.bytes = MAX_FILE_BYTES;
    received.check_size().unwrap();
}
