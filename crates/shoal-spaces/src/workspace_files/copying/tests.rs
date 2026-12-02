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
