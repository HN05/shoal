use super::*;
use crate::model::QueueEntry;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::{
    model::{DiskProblem, DiskStatus, QueuePart},
    protocol::{self, Body, Method, Operation, QueueMethod, Request, Response},
    space_names::SpaceName,
};
use tokio::net::UnixListener;

/// An attach that expects no picker, and accepts a start when `resumes`.
struct Quiet {
    resumes: bool,
}

impl Attaching for Quiet {
    fn pick_session<'a>(&self, _: &[&'a Session]) -> Result<&'a Session> {
        anyhow::bail!("unexpected session picker")
    }

    fn stopped_commands(&self, _: (SpaceNumber, &SpaceName), _: &[Vec<String>]) {}

    fn resuming(&self, entry: &QueueEntry) -> Result<()> {
        anyhow::ensure!(self.resumes, "unexpected resume of {}", entry.name);
        Ok(())
    }

    fn show_conversation(&self, _: crate::attach::Shown<'_>) {}

    fn typed_messages(&self) -> tokio::sync::mpsc::UnboundedReceiver<String> {
        tokio::sync::mpsc::unbounded_channel().1
    }
}

fn reserve_unavailable() -> DiskStatus {
    DiskStatus {
        machine: "hub".into(),
        path: "/state".into(),
        problem: DiskProblem::ReserveUnavailable,
        free_bytes: None,
        reopen_bytes: 1 << 30,
        cleanup_exhausted: false,
    }
}

/// A daemon at `paths` that answers each of `requests` requests with what
/// `answer` gives for its method, and whether that answer is paged.
fn daemon(
    paths: &CommandPaths,
    requests: usize,
    answer: impl Fn(Method) -> Result<(Body, bool)> + Send + 'static,
) -> Result<tokio::task::JoinHandle<Result<()>>> {
    let listener = UnixListener::bind(&paths.socket)?;
    Ok(tokio::spawn(async move {
        for _ in 0..requests {
            let (mut stream, _) = listener.accept().await?;
            let request: Request = protocol::read(&mut stream).await?;
            let (body, pages) = answer(request.method)?;
            protocol::write(&mut stream, &Response::new(request.id, body)).await?;
            if pages {
                protocol::write(&mut stream, &Response::new(request.id, Body::Ok)).await?;
            }
        }
        Ok(())
    }))
}

/// What an unnamed attach to `chat`, which shows `sessions`, gives a
/// daemon whose machine queue reports disk protection.
async fn unnamed_attach(
    temp: &std::path::Path,
    chat: shoal_protocol::model::Space,
    sessions: Vec<Session>,
    queue: impl Fn(Method) -> Result<Body> + Send + 'static,
    requests: usize,
    resumes: bool,
) -> Result<String> {
    let paths = CommandPaths::new(crate::paths::Paths::for_test(temp), None);
    paths.prepare()?;
    let daemon = daemon(&paths, requests, move |method| match method {
        Method::Operation(Operation::Queue(QueueMethod::ListMachineQueue(_))) => Ok((
            Body::QueuesEverywhere(vec![QueuePart::Disk(reserve_unavailable())]),
            true,
        )),
        method => Ok((queue(method)?, false)),
    })?;
    let env = Default::default();
    let attaching = Quiet { resumes };
    let steps = Steps {
        paths: &paths,
        env: &env,
        attaching: &attaching,
    };
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        steps.awake_session(Target::Chat(Box::new(chat)), None, sessions),
    )
    .await?;
    daemon.await??;
    Ok(result
        .err()
        .ok_or_else(|| anyhow::anyhow!("attached to a session"))?
        .to_string())
}

#[tokio::test]
async fn an_unnamed_attach_refuses_a_queued_launch_instead_of_selecting_its_empty_shell()
-> Result<()> {
    let temp = tempfile::tempdir_in("/tmp")?;
    let chat = shoal_protocol::test_support::chat("chat", None, "chat", temp.path());
    let queued: QueueEntry = serde_json::from_value(serde_json::json!({
        "id": "queued", "kind": "launch", "name": "chat", "agent": "claude",
        "state": "queued", "created_at": 0, "position": 1, "space_id": chat.id,
    }))?;
    let shell = Session::open(
        "empty-shell".into(),
        0,
        &Origin::created(HostName::Zmx, "empty-shell".into()),
    );
    let queue = move |method| match method {
        Method::Operation(Operation::Queue(QueueMethod::ListQueue)) => {
            Ok(Body::QueueEntries(vec![queued.clone()]))
        }
        method => anyhow::bail!("unexpected request: {method:?}"),
    };
    let message = unnamed_attach(temp.path(), chat, vec![shell], queue, 3, false).await?;
    for expected in ["disk protection", "remains queued", "shoal status"] {
        assert!(message.contains(expected), "{message}");
    }
    Ok(())
}

#[tokio::test]
async fn an_attach_refuses_a_restore_that_disk_protection_returns_to_the_queue() -> Result<()> {
    // A chat taken over from another machine has no session here, and the
    // agent its restore starts reserves its slot after the attach started it.
    let temp = tempfile::tempdir_in("/tmp")?;
    let chat = shoal_protocol::test_support::chat("chat", None, "chat", temp.path());
    let restore = |state: &str| -> Result<QueueEntry> {
        Ok(serde_json::from_value(serde_json::json!({
            "id": "restore", "kind": "restore", "name": "chat", "agent": "claude",
            "state": state, "created_at": 0, "position": 1, "space_id": chat.id,
            "execution": "e1",
        }))?)
    };
    let (queued, starting) = (restore("queued")?, restore("starting")?);
    let queue = move |method| match method {
        Method::Operation(Operation::Queue(QueueMethod::ListQueue)) => {
            Ok(Body::QueueEntries(vec![queued.clone()]))
        }
        Method::Operation(Operation::Queue(QueueMethod::QueueStart { .. })) => {
            Ok(Body::QueueEntry(starting.clone()))
        }
        method => anyhow::bail!("unexpected request: {method:?}"),
    };
    let message = unnamed_attach(temp.path(), chat, Vec::new(), queue, 4, true).await?;
    for expected in [
        "disk protection on hub",
        "restore",
        "remains queued",
        "Store reserve unavailable",
        "shoal status",
    ] {
        assert!(message.contains(expected), "{message}");
    }
    Ok(())
}
