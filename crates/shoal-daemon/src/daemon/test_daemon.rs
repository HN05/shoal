use crate::daemon::scope::Caller;
use shoal_protocol::scope_tokens::ScopeToken;
use std::{sync::Arc, time::Instant};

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

    pub async fn restart(&mut self) {
        self.accepting.abort();
        let _ = (&mut self.accepting).await;
        std::fs::remove_file(&self.manager.paths.socket).unwrap();
        self.accepting = accept(&self.manager);
    }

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

    pub async fn report_operation(&self, id: &str, report: Report) {
        super::requests::operations::entries::report(&self.manager, id, report, Caller::root())
            .await
            .unwrap();
    }

    pub async fn fail_preparation(&self, operation: &str, failure: Failure) {
        fail_preparation(&self.manager, operation, failure).await;
    }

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

    pub async fn raw(&self) -> UnixStream {
        UnixStream::connect(&self.manager.paths.socket)
            .await
            .unwrap()
    }
}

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
