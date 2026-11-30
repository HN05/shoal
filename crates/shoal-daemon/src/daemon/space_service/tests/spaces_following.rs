use std::fs;

use shoal_protocol::transcripts::{FollowStart, ReadTo};

use crate::daemon::spaces::following::{Client, Reads, Stopped, send_file_gained};

/// A follow's client on one end of a new connection, and the other end.
fn client(manager: &crate::daemon::Manager) -> (Client<'_>, tokio::net::UnixStream) {
    let (ours, theirs) = tokio::net::UnixStream::pair().unwrap();
    let (_, writer) = ours.into_split();
    let client = Client {
        daemon: manager,
        writer,
        id: 1,
        scope: None,
    };
    (client, theirs)
}

/// The chunk a follow that read the empty file `emptied.jsonl` as `seen`
/// says, if at all, sends of it.
async fn chunk_of_empty_file(seen: Option<ReadTo>) -> serde_json::Value {
    let (root, manager) = crate::daemon::test_support::manager().await;
    let (mut client, theirs) = client(&manager);
    let emptied = root.path().join("emptied.jsonl");
    fs::write(&emptied, "").unwrap();
    let file: std::path::PathBuf = "emptied.jsonl".into();
    let from = seen.map(|seen| (file.clone(), seen)).into_iter().collect();
    let mut reads = Reads::new(FollowStart { from, tail: None });
    send_file_gained(&mut client, &emptied, file, &mut reads)
        .await
        .unwrap();
    let mut line = String::new();
    let mut theirs = tokio::io::BufReader::new(theirs);
    tokio::io::AsyncBufReadExt::read_line(&mut theirs, &mut line)
        .await
        .unwrap();
    let frame: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(frame["type"], "session_bytes", "{frame}");
    let chunk = &frame["data"];
    assert_eq!(
        (&chunk["offset"], &chunk["size"], &chunk["data"]),
        (&0.into(), &0.into(), &"".into()),
        "{frame}"
    );
    chunk.clone()
}
#[tokio::test]
async fn a_follow_writes_nothing_once_a_restart_holds_operations_off() {
    let (_root, manager) = crate::daemon::test_support::manager().await;
    let (mut client, mut theirs) = client(&manager);
    let _quiet = manager.gates.quiesce().await;
    let sent = client.send(shoal_protocol::protocol::Body::Ok).await;
    let stopped = sent.unwrap_err().downcast::<Stopped>().unwrap();
    assert!(matches!(stopped, Stopped::Restarting), "{stopped}");
    drop(client);
    let mut written = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut theirs, &mut written)
        .await
        .unwrap();
    assert!(written.is_empty());
}

#[tokio::test]
async fn a_session_file_that_is_gone_waits_and_one_that_cannot_be_read_ends_the_follow() {
    let (root, manager) = crate::daemon::test_support::manager().await;
    let (mut client, _theirs) = client(&manager);
    let mut offsets = Reads::new(FollowStart::default());
    let gone = root.path().join("gone.jsonl");
    send_file_gained(&mut client, &gone, "gone.jsonl".into(), &mut offsets)
        .await
        .unwrap();
    // A directory opens but cannot be read.
    let unreadable = root.path().join("unreadable.jsonl");
    fs::create_dir(&unreadable).unwrap();
    let file = "unreadable.jsonl".into();
    let failed = send_file_gained(&mut client, &unreadable, file, &mut offsets).await;
    let stopped = failed.unwrap_err().downcast::<Stopped>().unwrap();
    assert!(matches!(stopped, Stopped::Unreadable(_)), "{stopped}");
}

#[tokio::test]
async fn a_file_emptied_since_it_was_read_comes_again_as_an_empty_reset() {
    let chunk = chunk_of_empty_file(Some(ReadTo { offset: 5, size: 5 })).await;
    assert_eq!(chunk["reset"], true, "{chunk}");
}

#[tokio::test]
async fn an_empty_file_a_follow_reads_first_comes_as_an_empty_chunk() {
    // As one emptied while the client was away, which it read before.
    let chunk = chunk_of_empty_file(None).await;
    assert!(chunk["reset"].is_null(), "{chunk}");
}

#[tokio::test]
async fn a_range_read_reaches_only_the_files_of_a_session_the_space_s_agents_reported() {
    let (temp, manager) = crate::daemon::test_support::manager().await;
    let checkout = crate::daemon::test_support::repository(temp.path(), "repo");
    let repo = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "work".into(), None, None, None)
        .await
        .unwrap();
    for session in ["written", "unwritten"] {
        super::spaces_sessions::agent(&manager, &workspace, "claude", session)
            .await
            .unwrap();
    }
    let project = manager.paths.home.join(".claude/projects/-work");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("written.jsonl"), "first\n").unwrap();
    fs::write(project.join("other.jsonl"), "other\n").unwrap();
    let space = manager.named("work").await;
    let read = async |session: &str, file: &str| {
        let (session, file) = (session.into(), file.into());
        let read = manager
            .spaces
            .read_session_file(&*manager, &space, session, file, 1..5);
        read.await.map_err(|error| format!("{error:#}"))
    };
    let bytes = read("written", "-work/written.jsonl").await.unwrap();
    assert_eq!(
        (bytes.offset, bytes.size, bytes.bytes().unwrap()),
        (1, 6, b"irst".to_vec())
    );
    for (session, file, refusal) in [
        ("written", "-work/other.jsonl", "has no file"),
        ("written", "-work/../-work/written.jsonl", "has no file"),
        ("unwritten", "-work/written.jsonl", "has no file"),
        ("unreported", "-work/written.jsonl", "reported a session"),
    ] {
        let refused = read(session, file).await.unwrap_err();
        assert!(refused.contains(refusal), "{session} {file}: {refused}");
    }
}
