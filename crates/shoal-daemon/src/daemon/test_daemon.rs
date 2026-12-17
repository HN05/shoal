//! A daemon serving the protocol on the socket of a temporary state
//! directory, for tests that connect to it the way the CLI and apps do.
use crate::daemon::scope::Caller;
use shoal_protocol::scope_tokens::ScopeToken;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use tokio::{
    net::{UnixListener, UnixStream},
    task::{JoinHandle, JoinSet},
};

use super::{Manager, Server, connections::Capacity, executions::ExecutionKind};
use crate::{
    daemon::test_support::{git, manager, repository},
    model::{Repository, Workspace},
};
use shoal_protocol::demos::Launch;
use shoal_protocol::protocol::operations::preparation::PreparationEvent;
use shoal_protocol::protocol::operations::{Failure, Report};
use shoal_protocol::space_names::SpaceSelector;

/// A generous guard against a hang; no test waits this long when it passes.
pub const HANG: Duration = Duration::from_secs(60);

/// Fail the first step of the preparation that the operation `operation`
/// carries out with `failure`, as the reports of its first worker do, and
/// take the steps the daemon then answers with until it ends the
/// preparation. The operation ends once that worker exits.
pub async fn fail_preparation(manager: &Manager, operation: &str, failure: Failure) {
    let worker = format!("{operation}/1");
    let mut failure = Some(failure);
    let mut event = PreparationEvent::Begun;
    loop {
        let stepping = manager.spaces.step_preparation(worker.clone(), event);
        let Some(step) = stepping.await.unwrap().step() else {
            break;
        };
        event = match failure.take() {
            Some(failure) => PreparationEvent::Failed { step, failure },
            None => PreparationEvent::Done { step, agent: None },
        };
    }
    assert!(failure.is_none(), "the preparation took no step to fail");
}

/// A daemon with a registered repository whose origin no test reaches.
pub struct TestDaemon {
    _root: tempfile::TempDir,
    pub manager: Arc<Manager>,
    pub repository: Repository,
    accepting: JoinHandle<()>,
}

impl TestDaemon {
    pub async fn start() -> Self {
        let (root, manager) = manager().await;
        let path = repository(root.path(), "repo");
        git(&path, &["config", "protocol.allow", "never"]);
        let repository = manager
            .repositories
            .register(path.to_str().unwrap().into(), None, None)
            .await
            .unwrap();
        git(
            &path,
            &["remote", "add", "origin", "https://github.com/team/repo"],
        );
        // The cached remote HEAD names the default branch without a fetch.
        git(
            &path,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        );
        let accepting = accept(&manager);
        Self {
            _root: root,
            manager,
            repository,
            accepting,
        }
    }

    /// Close every connection and listen again, as a restarted daemon does.
    pub async fn restart(&mut self) {
        self.accepting.abort();
        let _ = (&mut self.accepting).await;
        std::fs::remove_file(&self.manager.paths.socket).unwrap();
        self.accepting = accept(&self.manager);
    }

    /// The credential this daemon run gives its gateway.
    pub fn gateway_credential(&self) -> shoal_protocol::devices::GatewayCredential {
        self.manager.gateway.clone()
    }

    pub async fn scope_token(&self, workspace: &Workspace) -> ScopeToken {
        self.manager
            .spaces
            .issue_scope(&SpaceSelector::id(&workspace.id))
            .await
            .unwrap()
    }

    pub async fn workspace(&self, name: &str) -> Workspace {
        self.manager
            .create_workspace(
                &self.repository.id,
                name.into(),
                Some("HEAD".into()),
                None,
                None,
            )
            .await
            .unwrap()
    }

    /// Record a worker's `report` of operation `id`, as its request from
    /// the user does.
    pub async fn report_operation(&self, id: &str, report: Report) {
        super::requests::operations::entries::report(&self.manager, id, report, Caller::root())
            .await
            .unwrap();
    }

    /// See [`fail_preparation`].
    pub async fn fail_preparation(&self, operation: &str, failure: Failure) {
        fail_preparation(&self.manager, operation, failure).await;
    }

    /// Record `launch` as a demo running in `workspace`, as its wrapper
    /// does when it starts the demo's command.
    pub async fn run_demo(&self, workspace: &Workspace, launch: Launch) {
        let kind = ExecutionKind::Command;
        self.manager
            .agents
            .begin_execution_running(
                &*self.manager,
                workspace.id.as_str(),
                None,
                kind,
                Caller::root(),
                Some(launch),
            )
            .await
            .unwrap();
    }

    /// A raw connection to the socket.
    pub async fn raw(&self) -> UnixStream {
        UnixStream::connect(&self.manager.paths.socket)
            .await
            .unwrap()
    }
}

/// Serve the socket of `manager` as the daemon does until the task is
/// aborted, which ends its connections with it.
fn accept(manager: &Arc<Manager>) -> JoinHandle<()> {
    let listener = UnixListener::bind(&manager.paths.socket).unwrap();
    let server = Server {
        manager: manager.clone(),
        started: Instant::now(),
        managed: false,
        mismatches: Arc::new(crate::daemon::protocol_mismatch::Mismatches::new(
            None, false,
        )),
        exit: tokio::sync::mpsc::channel(1).0,
        capacity: Arc::new(Capacity::new(16, 16)),
    };
    tokio::spawn(async move {
        let mut connections = JoinSet::new();
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let server = server.clone();
            connections.spawn(async move {
                let operation = server.manager.gates.owned_operation().await;
                let _ = super::serve(stream, server, operation).await;
            });
        }
    })
}
