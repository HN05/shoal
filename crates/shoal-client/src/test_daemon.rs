use shoal_daemon::test_daemon::TestDaemon;
use shoal_protocol::{
    model::{QueueEntry, Workspace},
    protocol::{ErrorCode, OperationMethod, RemoteError, operations::WorkspaceStart},
};

use crate::connection::Connector;

pub(crate) trait Connect {
    fn connector(&self) -> Connector;

    async fn scoped(&self, workspace: &Workspace) -> Connector;
}

impl Connect for TestDaemon {
    fn connector(&self) -> Connector {
        Connector {
            paths: self.manager.paths.clone(),
            scope: None,
        }
    }

    async fn scoped(&self, workspace: &Workspace) -> Connector {
        self.connector().scope(self.scope_token(workspace).await)
    }
}

pub(crate) fn code<T: std::fmt::Debug>(result: anyhow::Result<T>) -> ErrorCode {
    let error = result.unwrap_err();
    match error.downcast_ref::<RemoteError>() {
        Some(remote) => remote.code.clone(),
        None => panic!("expected a refusal: {error:#}"),
    }
}

pub(crate) async fn queued_plan(
    daemon: &TestDaemon,
    entry: &QueueEntry,
) -> shoal_protocol::model::QueuedStart {
    let plan = daemon.manager.agents.queued_plan(&entry.id).await;
    plan.unwrap().start
}

pub(crate) fn start_workspace(daemon: &TestDaemon, start: WorkspaceStart) -> OperationMethod {
    OperationMethod::StartWorkspace {
        repository: daemon.repository.id.clone().into(),
        start,
        base: Some("HEAD".into()),
        path: None,
        git_profile: None,
        parent: None,
        id: None,
        options: Default::default(),
        issue: None,
        claim: Default::default(),
        pr: None,
        agent: None,
        waiting: None,
        blockers: Vec::new(),
        env: None,
        queue_entry: None,
    }
}
