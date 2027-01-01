use crate::daemon::scope::Caller;
use shoal_protocol::executions::TrackedAgent;
use std::sync::{Arc, Mutex};

use crate::daemon::test_support::{configure, git, manager, repository};
use crate::{
    daemon::{Manager, executions::ExecutionKind},
    model::{Actor, Workspace},
};
use serde_json::{Value, json};
use shoal_forge::test_support::Server;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_links::issue::Sharing;
use shoal_protocol::{links::issue::Claim, space_names::SpaceSelector};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Refuse {
    Nothing,
    Adding,
    Removing,
}

pub(crate) struct Fixture {
    _root: tempfile::TempDir,
    pub(crate) manager: std::sync::Arc<Manager>,
    pub(crate) server: Server,
    pub(crate) repository: crate::model::Repository,
    pub(crate) workspaces: Vec<Workspace>,
    refuse: Arc<Mutex<Refuse>>,
}

pub(crate) const USER: &str = "[issue]\nassign = \"user\"\n";

pub(crate) const AGENT_TOKEN: &str = "agent_token = \"agent\"\n";

impl Fixture {
    pub(crate) async fn new(names: &[&str], assignees: &[&str], config: &str) -> Self {
        Self::start(names, assignees, config, "").await
    }

    pub(crate) async fn start(
        names: &[&str],
        assignees: &[&str],
        config: &str,
        settings: &str,
    ) -> Self {
        let (root, manager) = manager().await;
        let path = repository(root.path(), "repo");
        let repository = manager
            .repositories
            .register(path.to_str().unwrap().into(), None, None)
            .await
            .unwrap();
        let mut workspaces = Vec::new();
        for name in names {
            let created =
                manager.create_workspace(&repository.id, (*name).into(), None, None, None);
            workspaces.push(created.await.unwrap());
        }
        let assigned = Arc::new(Mutex::new(logins(assignees)));
        let refuse = Arc::new(Mutex::new(Refuse::Nothing));
        let refusing = refuse.clone();
        let server = Server::start(move |request| {
            let body = match request.line.as_str() {
                "GET /api/v1/user" => match request.header("Authorization") {
                    Some("token agent") => json!({"login": "shoal-agent"}),
                    _ => json!({"login": "shoal-user"}),
                },
                "GET /api/v1/repos/team/repo/issues/7" => json!({"number": 7,
                    "title": "Bug", "state": "open", "assignees": *assigned.lock().unwrap()}),
                "PATCH /api/v1/repos/team/repo/issues/7" => {
                    let edit: Value = serde_json::from_str(&request.body).unwrap();
                    let edited: Vec<&str> = (edit["assignees"].as_array().unwrap().iter())
                        .map(|login| login.as_str().unwrap())
                        .collect();
                    let mut current = assigned.lock().unwrap();
                    let change = match edited.len() > current.len() {
                        true => Refuse::Adding,
                        false => Refuse::Removing,
                    };
                    if *refusing.lock().unwrap() == change {
                        return (403, Vec::new(), r#"{"message":"forbidden"}"#.into());
                    }
                    *current = logins(&edited);
                    json!({})
                }
                _ => return (404, Vec::new(), Vec::new()),
            };
            (200, Vec::new(), body.to_string().into())
        });
        let host = &server.host;
        let forge = format!(
            "[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n{settings}"
        );
        configure(&manager, &format!("{config}\n{forge}")).await;
        git(
            &path,
            &[
                "remote",
                "add",
                "origin",
                &format!("http://{host}/team/repo"),
            ],
        );
        Self {
            _root: root,
            manager,
            server,
            repository,
            workspaces,
            refuse,
        }
    }

    pub(crate) fn refuse(&self, change: Refuse) {
        *self.refuse.lock().unwrap() = change;
    }

    pub(crate) async fn link(&self, workspace: &Workspace) -> Vec<String> {
        self.link_as(workspace, Actor::User).await
    }

    pub(crate) async fn link_as(&self, workspace: &Workspace, assigner: Actor) -> Vec<String> {
        self.link_space(&workspace.id, assigner).await
    }

    pub(crate) async fn link_space(&self, id: &SpaceId, assigner: Actor) -> Vec<String> {
        let assignment = shoal_links::issue::Assignment::sole(assigner);
        self.claim(id, assignment).await.unwrap()
    }

    pub(crate) async fn link_shared(&self, workspace: &Workspace) -> Vec<String> {
        self.link_shared_as(workspace, Actor::User).await
    }

    pub(crate) async fn link_shared_as(
        &self,
        workspace: &Workspace,
        assigner: Actor,
    ) -> Vec<String> {
        let assignment = shoal_links::issue::Assignment {
            sharing: Sharing::Asked(Claim::Shared),
            ..shoal_links::issue::Assignment::sole(assigner)
        };
        self.claim(&workspace.id, assignment).await.unwrap()
    }

    pub(crate) async fn claim(
        &self,
        id: &SpaceId,
        assignment: shoal_links::issue::Assignment,
    ) -> anyhow::Result<Vec<String>> {
        let selector = SpaceSelector::id(id);
        let issue = "7".parse().unwrap();
        (self.manager.links)
            .set_issue(&*self.manager, &selector, &issue, assignment)
            .await
    }

    pub(crate) async fn unlink(&self, workspace: &Workspace) -> Vec<String> {
        let selector = SpaceSelector::id(&workspace.id);
        self.manager
            .links
            .clear_issue(&*self.manager, &selector, None)
            .await
            .unwrap()
    }

    pub(crate) fn changes(&self) -> Vec<Value> {
        let received = self.server.received();
        (received.iter())
            .filter(|request| request.line.starts_with("PATCH"))
            .map(|request| {
                serde_json::from_str::<Value>(&request.body).unwrap()["assignees"].clone()
            })
            .collect()
    }
}

pub(crate) fn logins(names: &[&str]) -> Vec<Value> {
    (names.iter())
        .map(|login| json!({"login": login}))
        .collect()
}

pub(crate) async fn run_agent(manager: &Manager, workspace: &Workspace) -> ExecutionId {
    let execution = manager
        .agents
        .begin_execution(
            manager,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let agent = TrackedAgent::named("claude");
    let id = execution.plan.id.clone();
    (manager.agents.track_agent(
        manager,
        &id,
        &agent,
        &workspace.id,
        &workspace.name,
        false,
        Default::default(),
    ))
    .await;
    id
}
