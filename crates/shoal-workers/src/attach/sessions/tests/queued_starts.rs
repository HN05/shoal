use super::*;
use crate::model::QueueEntry;
use shoal_core::test_support::stalls::guard;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::{
    model::{DiskProblem, DiskStatus, QueuePart},
    protocol::{self, Body, Method, Operation, QueueMethod, Request, Response},
    space_names::SpaceName,
};
use tokio::net::UnixListener;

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

struct Answers<Q> {
    queue: Q,
    disk: Option<DiskStatus>,
    requests: usize,
}

async fn unnamed_attach(
    temp: &std::path::Path,
    chat: shoal_protocol::model::Space,
    sessions: Vec<Session>,
    answers: Answers<impl Fn(Method) -> Result<Body> + Send + 'static>,
    resumes: bool,
) -> Result<String> {
    let paths = CommandPaths::new(crate::paths::Paths::for_test(temp), None);
    paths.prepare()?;
    let Answers {
        queue,
        disk,
        requests,
    } = answers;
    let daemon = daemon(&paths, requests, move |method| match method {
        Method::Operation(Operation::Queue(QueueMethod::ListMachineQueue(_))) => Ok((
            Body::QueuesEverywhere(disk.clone().into_iter().map(QueuePart::Disk).collect()),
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
    let result = guard(
        "the awake session",
        steps.awake_session(Target::Chat(Box::new(chat)), None, sessions),
    )
    .await;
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
    let answers = Answers {
        queue,
        disk: Some(reserve_unavailable()),
        requests: 3,
    };
    let message = unnamed_attach(temp.path(), chat, vec![shell], answers, false).await?;
    for expected in ["disk protection", "remains queued", "shoal status"] {
        assert!(message.contains(expected), "{message}");
    }
    Ok(())
}

fn restore(chat: &shoal_protocol::model::Space, state: &str) -> Result<QueueEntry> {
    Ok(serde_json::from_value(serde_json::json!({
        "id": "restore", "kind": "restore", "name": "chat", "agent": "claude",
        "state": state, "created_at": 0, "position": 1, "space_id": chat.id,
        "execution": "e1", "error": "the agent exited",
    }))?)
}

#[tokio::test]
async fn an_attach_refuses_a_restore_that_disk_protection_returns_to_the_queue() -> Result<()> {
    // A chat taken over from another machine has no session here, and the
    // agent its restore starts reserves its slot after the attach started it.
    let temp = tempfile::tempdir_in("/tmp")?;
    let chat = shoal_protocol::test_support::chat("chat", None, "chat", temp.path());
    let (queued, starting) = (restore(&chat, "queued")?, restore(&chat, "starting")?);
    let queue = move |method| match method {
        Method::Operation(Operation::Queue(QueueMethod::ListQueue)) => {
            Ok(Body::QueueEntries(vec![queued.clone()]))
        }
        Method::Operation(Operation::Queue(QueueMethod::QueueStart { .. })) => {
            Ok(Body::QueueEntry(starting.clone()))
        }
        method => anyhow::bail!("unexpected request: {method:?}"),
    };
    let answers = Answers {
        queue,
        disk: Some(reserve_unavailable()),
        requests: 4,
    };
    let message = unnamed_attach(temp.path(), chat, Vec::new(), answers, true).await?;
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

#[tokio::test]
async fn an_attach_keeps_waiting_for_a_start_returned_without_a_disk_hold() -> Result<()> {
    // A passing hold, such as a wait for the hub, returns the start. The
    // attach follows the entry to its next state, here a failure. With no
    // space recorded, no session lookup comes between the reads.
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = CommandPaths::new(crate::paths::Paths::for_test(temp.path()), None);
    paths.prepare()?;
    let chat = shoal_protocol::test_support::chat("chat", None, "chat", temp.path());
    let without_space = |state| -> Result<QueueEntry> {
        let mut entry = restore(&chat, state)?;
        entry.space_id = None;
        Ok(entry)
    };
    let listed = [without_space("queued")?, without_space("failed")?];
    let reads = std::sync::atomic::AtomicUsize::new(0);
    let daemon = daemon(&paths, 3, move |method| match method {
        Method::Operation(Operation::Queue(QueueMethod::ListQueue)) => {
            let read = reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let entry = listed
                .get(read)
                .context("the attach read the queue again")?;
            Ok((Body::QueueEntries(vec![entry.clone()]), false))
        }
        Method::Operation(Operation::Queue(QueueMethod::ListMachineQueue(_))) => {
            Ok((Body::QueuesEverywhere(Vec::new()), true))
        }
        method => anyhow::bail!("unexpected request: {method:?}"),
    })?;
    let starting = without_space("starting")?;
    let result = guard(
        "the entry's session",
        crate::attach::entry_session(&paths, &starting, None),
    )
    .await;
    daemon.await??;
    let message = result
        .err()
        .ok_or_else(|| anyhow::anyhow!("found a session"))?
        .to_string();
    assert!(message.contains("the agent exited"), "{message}");
    Ok(())
}

#[tokio::test]
async fn an_attach_to_a_launch_ends_its_wait_once_the_setup_before_it_fails() -> Result<()> {
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = CommandPaths::new(crate::paths::Paths::for_test(temp.path()), None);
    paths.prepare()?;
    let launch = |hold: Option<&str>| -> Result<QueueEntry> {
        Ok(serde_json::from_value(serde_json::json!({
            "id": "launch", "kind": "launch", "name": "work", "agent": "claude",
            "state": "queued", "created_at": 0, "position": 1,
            "blockers": ["its setup"], "setup_hold": hold,
        }))?)
    };
    let hold = "the setup of work failed; retry it with `shoal setup s7`";
    let listed = [launch(None)?, launch(Some(hold))?];
    let reads = std::sync::atomic::AtomicUsize::new(0);
    let daemon = daemon(&paths, 2, move |method| match method {
        Method::Operation(Operation::Queue(QueueMethod::ListQueue)) => {
            let read = reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let entry = listed
                .get(read)
                .context("the attach read the queue again")?;
            Ok((Body::QueueEntries(vec![entry.clone()]), false))
        }
        method => anyhow::bail!("unexpected request: {method:?}"),
    })?;
    let started = launch(None)?;
    let result = guard(
        "the launch's session",
        crate::attach::entry_session(&paths, &started, None),
    )
    .await;
    daemon.await??;
    let message = result.map(drop).unwrap_err().to_string();
    assert!(message.contains(hold), "{message}");
    assert!(message.contains("remains queued"), "{message}");
    Ok(())
}
