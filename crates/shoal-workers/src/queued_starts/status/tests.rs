use super::*;
use anyhow::Result;
use shoal_core::test_support::stalls::guard;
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

#[test]
fn only_a_started_entry_that_waits_again_returned_to_the_queue() -> Result<()> {
    let starting = launch("entry", QueueState::Starting)?;
    let queued = launch("entry", QueueState::Queued)?;
    assert!(returned_to_queue(&starting, &queued));
    // A start still in progress goes on, as does one never seen starting.
    assert!(!returned_to_queue(&starting, &starting));
    assert!(!returned_to_queue(&queued, &queued));
    Ok(())
}

async fn refused_requeued_launch(disk: Option<DiskStatus>, after_host: bool) -> Result<String> {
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
    let error = guard("the launch refusal", async {
        if after_host {
            Ok::<_, anyhow::Error>(launch_refusal(&paths, &original.id, &"space".into()).await)
        } else {
            Ok(crate::attach::entry_session(&paths, &original, None)
                .await
                .err())
        }
    })
    .await?;
    daemon.await??;
    Ok(error
        .ok_or_else(|| anyhow::anyhow!("attached to a refused launch"))?
        .to_string())
}

#[tokio::test]
async fn a_requeued_launch_reports_disk_protection_before_and_after_a_terminal_handoff()
-> Result<()> {
    let disk = DiskStatus {
        machine: "launch-mac".into(),
        path: "/state".into(),
        problem: DiskProblem::ReserveUnavailable,
        free_bytes: None,
        reopen_bytes: 1 << 30,
        cleanup_exhausted: false,
    };
    for after_host in [false, true] {
        let message = refused_requeued_launch(Some(disk.clone()), after_host).await?;
        for expected in [
            "disk protection",
            "remains queued",
            "Store reserve unavailable",
            "shoal status",
            "launch-mac",
        ] {
            assert!(message.contains(expected), "{message}");
        }
        let message = refused_requeued_launch(None, after_host).await?;
        for expected in ["remains queued", "shoal queue"] {
            assert!(message.contains(expected), "{message}");
        }
    }
    Ok(())
}
