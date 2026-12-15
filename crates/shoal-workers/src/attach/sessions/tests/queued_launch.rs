use super::*;
use crate::model::QueueEntry;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::{
    model::{DiskProblem, DiskStatus, QueuePart},
    protocol::{self, Body, Method, Operation, QueueMethod, Request, Response},
    space_names::SpaceName,
};
use tokio::net::UnixListener;

struct Quiet;

impl Attaching for Quiet {
    fn pick_session<'a>(&self, _: &[&'a Session]) -> Result<&'a Session> {
        anyhow::bail!("unexpected session picker")
    }

    fn stopped_commands(&self, _: (SpaceNumber, &SpaceName), _: &[Vec<String>]) {}

    fn resuming(&self, _: &QueueEntry) -> Result<()> {
        anyhow::bail!("unexpected launch resume")
    }

    fn show_conversation(&self, _: crate::attach::Shown<'_>) {}

    fn typed_messages(&self) -> tokio::sync::mpsc::UnboundedReceiver<String> {
        tokio::sync::mpsc::unbounded_channel().1
    }
}

#[tokio::test]
async fn an_unnamed_attach_refuses_a_queued_launch_instead_of_selecting_its_empty_shell()
-> Result<()> {
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = CommandPaths::new(crate::paths::Paths::for_test(temp.path()), None);
    paths.prepare()?;
    let listener = UnixListener::bind(&paths.socket)?;
    let chat = shoal_protocol::test_support::chat("chat", None, "chat", temp.path());
    let queued: QueueEntry = serde_json::from_value(serde_json::json!({
        "id": "queued", "kind": "launch", "name": "chat", "agent": "claude",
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
                    (Body::QueueEntries(vec![queued.clone()]), false)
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
    let env = Default::default();
    let steps = Steps {
        paths: &paths,
        env: &env,
        attaching: &Quiet,
    };
    let shell = Session::open(
        "empty-shell".into(),
        0,
        &Origin::created(HostName::Zmx, "empty-shell".into()),
    );
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        steps.awake_session(Target::Chat(Box::new(chat)), None, vec![shell]),
    )
    .await?;
    daemon.await??;
    let message = result
        .err()
        .ok_or_else(|| anyhow::anyhow!("selected the empty shell"))?
        .to_string();
    for expected in ["disk protection", "remains queued", "shoal status"] {
        assert!(message.contains(expected), "{message}");
    }
    Ok(())
}
