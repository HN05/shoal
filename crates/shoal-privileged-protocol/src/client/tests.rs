use std::{fs, os::unix::net::UnixListener, thread};

use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;
use crate::{MAX_FRAME, write_frame};

/// A stand-in service that gives one caller `reply`, or hangs up.
fn answering(reply: Option<Value>) -> (TempDir, Client) {
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("socket");
    let listener = UnixListener::bind(&socket).unwrap();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        read_frame(&mut stream).unwrap();
        if let Some(reply) = reply {
            write_frame(&mut stream, reply.to_string().as_bytes()).unwrap();
        }
    });
    (directory, Client::at(&socket))
}

fn replying(version: &str, answer: Value) -> (TempDir, Client) {
    answering(Some(json!({"version": version, "answer": answer})))
}

fn status_of(version: &str, answer: Value) -> Result<Status, Unavailable> {
    let (_directory, client) = replying(version, answer);
    client.status()
}

fn performed(answer: Value) -> Result<(), Unperformed> {
    let (_directory, client) = replying(VERSION, answer);
    client.perform(RunId::try_from("1".to_owned()).unwrap(), ())
}

#[test]
fn a_status_of_the_same_version_is_an_answer() {
    let status = status_of(VERSION, json!({"status": {"operations": []}}));
    assert_eq!(status, Ok(Status::default()));
}

#[test]
fn another_version_is_incompatible_whatever_it_answers() {
    let service = "0.0.1".to_owned();
    for answer in [
        json!({"status": {"operations": []}}),
        json!({"refused": "incompatible"}),
        json!({"from_the_future": 1}),
    ] {
        let expected = Unavailable::Incompatible {
            service: service.clone(),
        };
        assert_eq!(status_of(&service, answer), Err(expected));
    }
}

#[test]
fn a_denied_caller_learns_so_from_any_version() {
    let denied = json!({"refused": "denied"});
    for version in [VERSION, "0.0.1"] {
        let status = status_of(version, denied.clone());
        assert_eq!(status, Err(Unavailable::Denied));
    }
}

#[test]
fn a_run_ends_as_the_service_says() {
    assert_eq!(performed(json!("done")), Ok(()));
    assert_eq!(
        performed(json!({"refused": {"rejected": "gone"}})),
        Err(Unperformed::Rejected("gone".to_owned()))
    );
    assert_eq!(
        performed(json!({"refused": {"unsettled": "disk"}})),
        Err(Unperformed::Unsettled("disk".to_owned()))
    );
    assert_eq!(
        performed(json!({"refused": "busy"})),
        Err(Unperformed::Unavailable(Unavailable::Busy))
    );
}

#[test]
fn a_run_too_long_to_send_is_rejected_without_a_service() {
    let client = Client::at(Path::new("/nonexistent/socket"));
    let id = RunId::try_from("1".to_owned()).unwrap();

    let performed = client.perform(id, "x".repeat(MAX_FRAME));

    assert!(
        matches!(performed, Err(Unperformed::Rejected(_))),
        "{performed:?}"
    );
}

/// The service's policy decided nothing about this caller.
#[test]
fn a_socket_the_filesystem_guards_is_no_denial() {
    for error in [Errno::ACCESS, Errno::PERM] {
        assert_eq!(unreached(&error), lost(error));
    }
}

#[test]
fn a_missing_socket_is_absence_and_a_dead_one_is_loss() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("none/socket");
    assert_eq!(Client::at(&missing).status(), Err(Unavailable::Absent));

    let dead = directory.path().join("dead");
    drop(UnixListener::bind(&dead).unwrap());
    let status = Client::at(&dead).status();
    assert!(matches!(status, Err(Unavailable::Lost(_))), "{status:?}");

    let file = directory.path().join("file");
    fs::write(&file, "").unwrap();
    let status = Client::at(&file).status();
    assert!(matches!(status, Err(Unavailable::Lost(_))), "{status:?}");
}

#[test]
fn a_service_that_hangs_up_or_babbles_is_lost() {
    let (_directory, client) = answering(None);
    let status = client.status();
    assert!(matches!(status, Err(Unavailable::Lost(_))), "{status:?}");

    let (_directory, client) = answering(Some(json!("babble")));
    let status = client.status();
    assert!(matches!(status, Err(Unavailable::Lost(_))), "{status:?}");
}

#[test]
fn a_refusal_sent_before_the_request_is_read_still_arrives() {
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("socket");
    let listener = UnixListener::bind(&socket).unwrap();
    let refusing = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let denied = json!({"version": VERSION, "answer": {"refused": "denied"}});
        write_frame(&mut stream, denied.to_string().as_bytes()).unwrap();
        stream.flush().unwrap();
    });

    assert_eq!(Client::at(&socket).status(), Err(Unavailable::Denied));
    refusing.join().unwrap();
}

#[test]
fn a_silent_service_is_lost_once_the_limit_passes() {
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("socket");
    let _listener = UnixListener::bind(&socket).unwrap();
    let client = Client {
        status_limit: Duration::from_millis(20),
        ..Client::at(&socket)
    };

    let status = client.status();

    assert!(matches!(status, Err(Unavailable::Lost(_))), "{status:?}");
}
