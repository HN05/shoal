use shoal_privileged_protocol::OperationStatus;

use super::*;

fn found(status: Result<Status, Unavailable>) -> Option<String> {
    finding(&status)
}

#[test]
fn a_test_daemon_reaches_no_service() {
    assert!(installed(&HostReadings::fixed()).is_none());
}

#[test]
fn a_machine_without_the_service_is_nothing_to_report() {
    assert_eq!(found(Err(Unavailable::Absent)), None);
}

#[test]
fn a_service_that_cannot_help_is_reported_once_by_its_reason() {
    let incompatible = Unavailable::Incompatible {
        service: "0.0.1".to_owned(),
    };
    for (unavailable, reason) in [
        (Unavailable::Denied, "does not name this user"),
        (incompatible, "0.0.1"),
        (Unavailable::Misconfigured, "journalctl"),
        (Unavailable::Busy, "too many requests"),
        (Unavailable::Lost("reset".to_owned()), "reset"),
    ] {
        let line = found(Err(unavailable)).unwrap();
        assert!(line.contains(reason), "{line}");
        assert!(line.contains("going on without it"), "{line}");
    }
}

#[test]
fn the_offered_operations_are_named() {
    let operation = |name: &str, unavailable: Option<&str>| OperationStatus {
        name: name.to_owned(),
        unavailable: unavailable.map(str::to_owned),
    };
    let offers = |operations| found(Ok(Status { operations })).unwrap();

    let none = offers(Vec::new());
    assert_eq!(none, "the privileged service offers no operation");
    let some = offers(vec![
        operation("one", None),
        operation("two", Some("no Btrfs")),
    ]);
    assert_eq!(
        some,
        "the privileged service offers one, two (unavailable: no Btrfs)"
    );
}

#[tokio::test]
async fn a_lost_service_answers_like_any_other() {
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("socket");
    assert_eq!(status(Client::at(&socket)).await, Err(Unavailable::Absent));

    drop(std::os::unix::net::UnixListener::bind(&socket).unwrap());
    let lost = status(Client::at(&socket)).await;
    assert!(matches!(lost, Err(Unavailable::Lost(_))), "{lost:?}");
}
