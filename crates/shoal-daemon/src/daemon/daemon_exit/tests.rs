use crate::daemon::scope::Caller;
use shoal_core::test_support::stalls::guard;
use shoal_ids::execution_ids::ExecutionId;
use std::sync::Arc;

use tokio::{io::BufReader, net::UnixStream, task::JoinHandle};

use super::*;
use crate::{
    daemon::{
        execution_connection::{ExecutionContext, execute},
        executions::ExecutionKind,
        notifications::AlertKind,
        test_support::{manager, repository},
    },
    model::Workspace,
    protocol::{self, Body, Control, ExecutionEvent, Response},
};
use shoal_protocol::space_names::SpaceSelector;

async fn read<T: serde::de::DeserializeOwned>(stream: &mut BufReader<UnixStream>) -> T {
    guard("the daemon's message", protocol::read(stream))
        .await
        .unwrap()
}

/// A workspace running a connected command, and an agent stopped earlier
/// whose restore waits in the queue.
struct Running {
    _root: tempfile::TempDir,
    manager: Arc<Manager>,
    workspace: Workspace,
    connection: BufReader<UnixStream>,
    executing: JoinHandle<anyhow::Result<()>>,
}

impl Running {
    async fn start() -> Self {
        let (root, manager) = manager().await;
        let path = repository(root.path(), "repo");
        let repo = manager
            .repositories
            .register(path.to_str().unwrap().into(), None, None)
            .await
            .unwrap();
        let workspace = manager
            .create_workspace(&repo.id, "worker".into(), None, None, None)
            .await
            .unwrap();
        let wrapper = crate::process::identity::capture(std::process::id())
            .unwrap()
            .unwrap();
        let (client, server) = UnixStream::pair().unwrap();
        let executing = tokio::spawn(execute(
            server,
            1,
            manager.agents.clone(),
            manager.clone(),
            ExecutionContext {
                worktree: None,
                space: SpaceSelector::id(&workspace.id),
                wrapper: wrapper.clone(),
                kind: ExecutionKind::Command,
                agent: None,
                recover: false,
                reattach: false,
                job: false,
                jobserver: false,
                shoal_run: false,
                cache_claim: None,
                publish: false,
                queue_entry: None,
                demo: None,
                origin: None,
                merge: None,
                caller: Caller::root().clone(),
            },
            manager.gates.owned_operation().await,
        ));
        let mut connection = BufReader::new(client);
        let response: Response = read(&mut connection).await;
        assert!(
            matches!(response.body, Body::Execution(_)),
            "execution was not registered"
        );
        let started = ExecutionEvent::Started {
            account: None,
            child: None,
            group_id: wrapper.pid,
            restored: false,
            restored_from: Vec::new(),
            reports_status: false,
        };
        protocol::write(connection.get_mut(), &started)
            .await
            .unwrap();
        assert!(matches!(read(&mut connection).await, Control::Started));
        (manager.agents.seed_stopping(
            &*manager,
            &workspace.id,
            &ExecutionId::from("earlier"),
            &shoal_protocol::executions::TrackedAgent::named("claude"),
        ))
        .await
        .unwrap();
        manager
            .agents
            .queue_stopped_restore(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                &ExecutionId::from("earlier"),
                Default::default(),
            )
            .await
            .unwrap();
        Self {
            _root: root,
            manager,
            workspace,
            connection,
            executing,
        }
    }

    /// End the daemon's work with `ending`, answering the stop it sends,
    /// which the returned control was.
    async fn end(mut self, ending: Ending) -> (Self, Control) {
        let ending = tokio::spawn({
            let manager = self.manager.clone();
            async move { manager.end_work(ending).await }
        });
        let control: Control = read(&mut self.connection).await;
        // No execution starts while the stop runs, to outlive it.
        self.manager
            .agents
            .begin_execution(
                &*self.manager,
                self.workspace.id.as_str(),
                None,
                ExecutionKind::Command,
                Caller::root(),
            )
            .await
            .expect_err("an execution registered while the daemon stops work");
        let finished = ExecutionEvent::Finished {
            exit_code: 143,
            error: None,
            memory: None,
        };
        protocol::write(self.connection.get_mut(), &finished)
            .await
            .unwrap();
        assert!(matches!(
            read(&mut self.connection).await,
            Control::Finished { complete: true }
        ));
        guard("the execution's end", &mut self.executing)
            .await
            .unwrap()
            .unwrap();
        guard("the end of the daemon's work", ending).await.unwrap();
        (self, control)
    }

    async fn queued_restore(&self) -> bool {
        self.manager
            .agents
            .queued_stopped_restores()
            .await
            .unwrap()
            .contains("earlier")
    }

    async fn notifications(&self, kind: AlertKind) -> Vec<String> {
        let notifications = self.manager.notifications.list(true, 10).await.unwrap();
        notifications
            .into_iter()
            .filter(|notification| notification.kind == kind)
            .map(|notification| notification.message)
            .collect()
    }
}

#[tokio::test]
async fn a_signal_stops_work_saved_first_keeping_its_restores() {
    let (running, control) = Running::start().await.end(Ending::Save).await;
    assert!(
        matches!(
            &control,
            Control::Pause {
                removed: false,
                shutdown: true,
                ..
            }
        ),
        "{control:?}"
    );
    assert!(running.queued_restore().await);
    assert_eq!(
        running.notifications(AlertKind::DaemonStopped).await.len(),
        1
    );
}

#[tokio::test]
async fn daemon_stop_stops_work_as_stop_all_does() {
    let (running, control) = Running::start().await.end(Ending::Stop).await;
    assert!(
        matches!(
            &control,
            Control::Pause {
                removed: false,
                shutdown: false,
                ..
            }
        ),
        "{control:?}"
    );
    // Agents stay down until `shoal resume`.
    assert!(!running.queued_restore().await);
    let saved = running
        .manager
        .agents
        .saved(&running.workspace.id)
        .await
        .unwrap();
    assert!(saved.agents.is_empty(), "{:?}", saved.agents);
    assert!(
        running
            .notifications(AlertKind::DaemonStopped)
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn a_restart_and_a_signal_after_a_system_shutdown_stop_leave_work_alone() {
    use futures_util::FutureExt;
    let mut running = Running::start().await;
    guard(
        "the detaching end of work",
        running.manager.end_work(Ending::Detach),
    )
    .await;
    // A signal during a system shutdown's stop waits for that stop.
    let mut stopping = running.manager.agents.shutdown_stopped().lock().await;
    let mut signaled = Box::pin(running.manager.end_work(Ending::Save));
    assert!(signaled.as_mut().now_or_never().is_none());
    *stopping = true;
    drop(stopping);
    guard("the signal", signaled).await;
    assert!(running.queued_restore().await);
    // The connection still runs: the next control answers its exit.
    let finished = ExecutionEvent::Finished {
        exit_code: 0,
        error: None,
        memory: None,
    };
    protocol::write(running.connection.get_mut(), &finished)
        .await
        .unwrap();
    assert!(matches!(
        read(&mut running.connection).await,
        Control::Finished { complete: true }
    ));
    guard("the execution's end", &mut running.executing)
        .await
        .unwrap()
        .unwrap();
    assert!(
        running
            .notifications(AlertKind::DaemonStopped)
            .await
            .is_empty()
    );
}
