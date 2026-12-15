use super::*;
use crate::{
    client::connection::CommandPaths,
    terminal::{Session, Sessions},
};
use futures_util::future::BoxFuture;
use shoal_protocol::{
    model::{DiskProblem, DiskStatus, QueueEntry, QueuePart},
    protocol::{self, Body, Method, Operation, QueueMethod, Request, Response},
    sessions::Origin,
};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::net::UnixListener;

struct SuccessfulHost(AtomicBool);

impl Sessions for SuccessfulHost {
    fn session_at<'a>(&'a self, _: &'a Origin) -> BoxFuture<'a, Result<Option<Session>>> {
        Box::pin(async { Ok(None) })
    }
}

impl Attaches for SuccessfulHost {
    fn run_agent<'a>(
        &'a self,
        _: &'a Start<'a>,
        _: Owner<'a>,
        _: &'a crate::agent::Agent,
    ) -> BoxFuture<'a, Result<String>> {
        self.0.store(true, Ordering::SeqCst);
        Box::pin(async { Ok("empty-session".into()) })
    }

    fn launcher_program(&self) -> &'static str {
        "fixture"
    }
}

#[tokio::test]
async fn a_successful_host_return_still_reports_a_requeued_launch() -> Result<()> {
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = CommandPaths::new(crate::paths::Paths::for_test(temp.path()), None);
    paths.prepare()?;
    let listener = UnixListener::bind(&paths.socket)?;
    let chat = space(serde_json::json!({
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "workdir": {"kind": "root_dir", "path": temp.path()},
    }));
    let renewed: QueueEntry = serde_json::from_value(serde_json::json!({
        "id": "renewed", "kind": "launch", "name": "chat", "agent": "claude",
        "state": "queued", "created_at": 0, "position": 1, "space_id": chat.id,
    }))?;
    let disk = DiskStatus {
        machine: "launch-mac".into(),
        path: "/state".into(),
        problem: DiskProblem::ReserveUnavailable,
        free_bytes: None,
        reopen_bytes: 1 << 30,
        cleanup_exhausted: false,
    };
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
                    Body::QueuesEverywhere(vec![QueuePart::Disk(disk.clone())]),
                    true,
                ),
                method => anyhow::bail!("unexpected request: {method:?}"),
            };
            protocol::write(&mut stream, &Response::new(request.id, body)).await?;
            if pages {
                protocol::write(&mut stream, &Response::new(request.id, Body::Ok)).await?;
            }
        }
        Ok::<_, anyhow::Error>(())
    });
    let launch = crate::env::Launch::default().in_slot_of("original".into());
    let caller = Caller {
        launch: &launch,
        ..Caller::of(&paths)
    };
    let start = Start {
        state: &paths.state,
        origin: None,
        cwd: temp.path(),
        label: "chat",
        focus: true,
        split: None,
        argv: &[],
        env: &[],
        nested_in: None,
        inherited: caller.env,
    };
    let host = SuccessfulHost(AtomicBool::new(false));
    let space = AgentSpace::of(&chat);
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        run_agent_session(caller, &host, &start, &space, &"claude".into()),
    )
    .await?;
    daemon.await??;
    assert!(
        host.0.load(Ordering::SeqCst),
        "host did not run the agent callback"
    );
    let message = result
        .expect_err("the requeued launch returned success")
        .to_string();
    assert!(message.contains("disk protection"), "{message}");
    assert!(message.contains("remains queued"), "{message}");
    Ok(())
}
