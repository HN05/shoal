use super::*;
use shoal_protocol::model::{DiskProblem, DiskStatus, QueuePart};
use shoal_protocol::protocol::{self, Body, Method, Operation, QueueMethod, Request, Response};
use tokio::net::UnixListener;

fn launch(id: &str, state: QueueState) -> Result<QueueEntry> {
    Ok(serde_json::from_value(serde_json::json!({
        "id": id, "kind": "launch", "repository_id": "repo",
        "name": "work", "agent": "claude", "state": state,
        "position": 1, "created_at": 0, "space_id": "space",
    }))?)
}

#[test]
fn a_requeued_launch_is_recognized_only_in_its_own_space() -> Result<()> {
    let original = launch("original", QueueState::Starting)?;
    let renewed = launch("renewed", QueueState::Queued)?;
    assert!(
        requeued_launch(&original, std::slice::from_ref(&renewed)),
        "{renewed:?}"
    );
    let mut other = renewed;
    other.space_id = Some("another".into());
    assert!(
        !requeued_launch(&original, std::slice::from_ref(&other)),
        "{other:?}"
    );
    other.space_id = None;
    assert!(
        !requeued_launch(&original, std::slice::from_ref(&other)),
        "{other:?}"
    );
    for state in [QueueState::Starting, QueueState::Failed] {
        let renewed = launch("renewed", state)?;
        assert!(
            !requeued_launch(&original, std::slice::from_ref(&renewed)),
            "{renewed:?}"
        );
    }
    let mut restore = launch("restore", QueueState::Queued)?;
    restore.kind = QueueKind::Restore;
    assert!(
        !requeued_launch(&original, std::slice::from_ref(&restore)),
        "{restore:?}"
    );
    Ok(())
}

async fn refused_requeued_launch(disk: Option<DiskStatus>) -> Result<String> {
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = CommandPaths::new(crate::paths::Paths::for_test(temp.path()), None);
    paths.prepare()?;
    let listener = UnixListener::bind(&paths.socket)?;
    let original = launch("original", QueueState::Starting)?;
    let renewed = launch("renewed", QueueState::Queued)?;
    let daemon = tokio::spawn(async move {
        for _ in 0..3 {
            let (mut stream, _) = listener.accept().await?;
            let request: Request = protocol::read(&mut stream).await?;
            let (body, pages) = match request.method {
                Method::Operation(Operation::Queue(QueueMethod::ListQueue)) => {
                    (Body::QueueEntries(vec![renewed.clone()]), false)
                }
                Method::Operation(Operation::Queue(QueueMethod::StartedLaunch { .. })) => {
                    (Body::StartedLaunch(None), false)
                }
                Method::Operation(Operation::Queue(QueueMethod::ListMachineQueue(_))) => (
                    Body::QueuesEverywhere(disk.clone().into_iter().map(QueuePart::Disk).collect()),
                    true,
                ),
                method => anyhow::bail!("unexpected request before launch refusal: {method:?}"),
            };
            protocol::write(&mut stream, &Response::new(request.id, body)).await?;
            if pages {
                protocol::write(&mut stream, &Response::new(request.id, Body::Ok)).await?;
            }
        }
        Ok::<_, anyhow::Error>(())
    });
    let error = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        entry_session(&paths, &original, None),
    )
    .await?
    .err();
    daemon.await??;
    Ok(error
        .ok_or_else(|| anyhow::anyhow!("attached to a refused launch"))?
        .to_string())
}

#[tokio::test]
async fn a_requeued_launch_returns_the_disk_error_before_looking_for_terminal_sessions()
-> Result<()> {
    let disk = DiskStatus {
        machine: "launch-mac".into(),
        path: "/state".into(),
        problem: DiskProblem::ReserveUnavailable,
        free_bytes: None,
        reopen_bytes: 1 << 30,
        cleanup_exhausted: false,
    };
    let message = refused_requeued_launch(Some(disk)).await?;
    for expected in [
        "disk protection",
        "remains queued",
        "Store reserve unavailable",
        "shoal status",
        "launch-mac",
    ] {
        assert!(message.contains(expected), "{message}");
    }
    let message = refused_requeued_launch(None).await?;
    for expected in ["remains queued", "shoal queue"] {
        assert!(message.contains(expected), "{message}");
    }
    Ok(())
}

fn found() -> Option<(SpaceId, String)> {
    Some(("space".into(), "work".into()))
}

fn settles(start: Start, found: Option<(SpaceId, String)>) -> Result<Option<String>, String> {
    let name = SpaceName::from("work");
    (settled(&name, &start, found))
        .map(|found| found.map(|(_, session)| session))
        .map_err(|error| format!("{error:#}"))
}

#[test]
fn an_entry_its_agent_took_waits_until_the_host_lists_the_agents_session() {
    let registered = || Start::Registered("space".into());

    assert_eq!(settles(registered(), None), Ok(None));
    assert_eq!(settles(registered(), found()), Ok(Some("work".into())));
}

#[test]
fn a_queued_entry_waits_for_its_agents_session() {
    assert_eq!(settles(Start::Queued(None), None), Ok(None));
    let queued = Start::Queued(Some("space".into()));
    assert_eq!(settles(queued, found()), Ok(Some("work".into())));
}

#[test]
fn an_entry_that_left_without_an_agent_is_refused_unless_its_session_runs() {
    let refused = settles(Start::Left, None).unwrap_err();
    assert!(refused.contains("did not start"), "{refused}");
    // A restore its waiting wrapper carried out leaves no record of the
    // workspace, and its agent runs again in the session it had.
    assert_eq!(settles(Start::Left, found()), Ok(Some("work".into())));
}
