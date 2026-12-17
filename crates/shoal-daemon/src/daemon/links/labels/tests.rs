use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use serde_json::{Value, json};
use shoal_forge::test_support::{Received, Reply, Server};
use shoal_forge_types::conventions::labels::change::{LabelColor, LabelEdit, NewLabel};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    approvals::{ApprovalRequest, DecisionStatus, ProposalDecision},
    links::label::{LabelChange, LabelOutcome},
    space_names::SpaceSelector,
};

use crate::{
    daemon::{
        Manager,
        scope::{Access, Caller},
        test_support::{configure, git, manager, repository},
    },
    protocol::{ItemContext, RepoTarget},
};

/// The repository labels a GitHub server holds, which its label requests
/// list, create and edit. While `lose_next_write` is set, the server makes
/// the next write and replies with an error.
fn label_server(labels: Arc<Mutex<Vec<Value>>>, lose_next_write: Arc<AtomicBool>) -> Server {
    Server::start(move |received| {
        let reply = answer(&labels, received);
        let write = !received.line.starts_with("GET ");
        if write && lose_next_write.swap(false, Ordering::SeqCst) {
            return (500, Vec::new(), "{}".into());
        }
        reply
    })
}

fn answer(labels: &Mutex<Vec<Value>>, received: &Received) -> Reply {
    let mut labels = labels.lock().unwrap();
    let body: Value = serde_json::from_str(&received.body).unwrap_or(Value::Null);
    let (method, path) = received.line.split_once(' ').unwrap();
    let path = path.split(['?', ' ']).next().unwrap();
    let reply = |label: &Value| (200, Vec::new(), label.to_string().into());
    match (method, path.split_once("/labels")) {
        ("GET", Some((_, ""))) => reply(&Value::Array(labels.clone())),
        ("POST", Some((_, ""))) => {
            let mut label = body;
            label["id"] = json!(labels.len() + 1);
            labels.push(label.clone());
            reply(&label)
        }
        ("PATCH", Some((_, name))) => {
            let name = name.trim_start_matches('/').replace("%2F", "/");
            let label = (labels.iter_mut())
                .find(|label| label["name"] == name.as_str())
                .unwrap();
            for (field, value) in body.as_object().unwrap() {
                let field = if field == "new_name" { "name" } else { field };
                label[field] = value.clone();
            }
            reply(label)
        }
        _ => (404, Vec::new(), "{}".into()),
    }
}

struct Fixture {
    _root: tempfile::TempDir,
    manager: Arc<Manager>,
    repository: RepositoryId,
    target: RepoTarget,
    caller: Caller,
    labels: Arc<Mutex<Vec<Value>>>,
    lose_next_write: Arc<AtomicBool>,
    server: Server,
}

impl Fixture {
    async fn new() -> Self {
        let (root, manager) = manager().await;
        let path = repository(root.path(), "repo");
        let repo = (manager.repositories)
            .register(path.to_str().unwrap().into(), None, None)
            .await
            .unwrap();
        let workspace = (manager.create_workspace(&repo.id, "api".into(), None, None, None))
            .await
            .unwrap();
        let labels = Arc::<Mutex<Vec<Value>>>::default();
        let lose_next_write = Arc::<AtomicBool>::default();
        let server = label_server(labels.clone(), lose_next_write.clone());
        let host = &server.host;
        git(
            &path,
            &[
                "remote",
                "add",
                "origin",
                &format!("http://{host}/team/repo"),
            ],
        );
        configure(
            &manager,
            &format!("[machine.forges.\"{host}\"]\ntype = \"github\"\nagent_token = \"agent\"\n"),
        )
        .await;
        let caller = Caller {
            space_id: workspace.id.clone(),
            execution: None,
            granted: None,
            access: Access::Full,
            vouched: None,
            device: None,
        };
        Self {
            _root: root,
            manager,
            repository: repo.id,
            target: RepoTarget::from(ItemContext::space(SpaceSelector::id(&workspace.id))),
            caller,
            labels,
            lose_next_write,
            server,
        }
    }

    async fn allow(&self, labels: &str) {
        let config = format!("[permissions]\nlabels = '{labels}'\n");
        (self
            .manager
            .write_local_config(&self.repository, Some(config)))
        .await
        .unwrap();
    }

    async fn change(&self, change: LabelChange) -> anyhow::Result<LabelOutcome> {
        let manager = &self.manager;
        (manager.links)
            .change_label(&**manager, &self.target, change, &self.caller)
            .await
    }

    async fn propose(&self, change: LabelChange) -> ApprovalRequest {
        match self.change(change).await.unwrap() {
            LabelOutcome::Proposed(proposed) => *proposed.proposed,
            LabelOutcome::Changed(changed) => panic!("changed at once: {changed:?}"),
        }
    }

    async fn approve(
        &self,
        request: &ApprovalRequest,
        decision: ProposalDecision,
    ) -> anyhow::Result<ApprovalRequest> {
        let manager = &self.manager;
        (manager.coordination)
            .decide_approval(&**manager, request.number, true, None, decision, None)
            .await
    }

    async fn status(&self, request: &ApprovalRequest) -> DecisionStatus {
        let request = self.manager.coordination.approval_by_key(&request.key);
        request.await.unwrap().unwrap().status
    }

    async fn stored_result(&self, request: &ApprovalRequest) -> String {
        let stored = self.manager.coordination.approval_by_key(&request.key);
        let stored = stored.await.unwrap().unwrap();
        stored.proposed_label().unwrap().result.name.clone()
    }

    fn writes(&self) -> Vec<(String, Value)> {
        (self.server.received().into_iter())
            .filter(|received| !received.line.starts_with("GET "))
            .map(|received| {
                let body = serde_json::from_str(&received.body).unwrap_or(Value::Null);
                (received.line, body)
            })
            .collect()
    }

    fn label(&self, name: &str) -> Value {
        let labels = self.labels.lock().unwrap();
        let label = labels.iter().find(|label| label["name"] == name);
        label
            .cloned()
            .unwrap_or_else(|| panic!("no {name} in {labels:?}"))
    }
}

fn edit(name: &str, edit: LabelEdit) -> LabelChange {
    LabelChange::Edit {
        name: name.into(),
        edit,
    }
}

#[tokio::test]
async fn an_approved_label_proposal_applies_the_approvers_changes_once() {
    let fixture = Fixture::new().await;
    fixture.allow("propose").await;
    let request = (fixture.propose(LabelChange::Create(NewLabel::named("area/quay")))).await;
    assert!(fixture.writes().is_empty(), "{:?}", fixture.writes());

    let decision = ProposalDecision {
        color: Some(LabelColor::parse("#d73a4a").unwrap()),
        description: Some("Quay".into()),
        ..ProposalDecision::default()
    };
    let approved = fixture.approve(&request, decision).await.unwrap();
    assert_eq!(approved.status, DecisionStatus::Approved);
    let writes = fixture.writes();
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert_eq!(
        writes[0].1,
        json!({"name": "area/quay", "color": "d73a4a", "description": "Quay"})
    );
    fixture
        .approve(&request, Default::default())
        .await
        .unwrap_err();
    assert_eq!(fixture.writes().len(), 1);

    let manager = &fixture.manager;
    let listed = (manager.links)
        .labels(&**manager, &fixture.target, &fixture.caller)
        .await
        .unwrap();
    let listed: Vec<_> = (listed.iter())
        .map(|label| (label.name.as_str(), label.color.as_str()))
        .collect();
    assert_eq!(listed, [("area/quay", "#d73a4a")]);
}

#[tokio::test]
async fn a_label_changed_since_its_proposal_outdates_the_proposal() {
    let fixture = Fixture::new().await;
    fixture.allow("direct").await;
    (fixture.change(LabelChange::Create(NewLabel::named("type/bug"))))
        .await
        .unwrap();
    fixture.allow("propose").await;
    let rename = LabelEdit {
        name: Some("type/defect".into()),
        ..LabelEdit::default()
    };
    let request = fixture.propose(edit("type/bug", rename)).await;
    fixture.labels.lock().unwrap()[0]["color"] = json!("0052cc");

    let refused = fixture.approve(&request, Default::default()).await;
    let refused = format!("{:#}", refused.unwrap_err());
    assert!(refused.contains("outdated"), "{refused}");
    assert_eq!(fixture.status(&request).await, DecisionStatus::Outdated);
    assert_eq!(fixture.label("type/bug")["color"], "0052cc");
    assert_eq!(fixture.writes().len(), 1);
}

#[tokio::test]
async fn the_labels_permission_decides_whether_an_agent_changes_labels() {
    let fixture = Fixture::new().await;
    fixture.allow("deny").await;
    let refused = (fixture.change(LabelChange::Create(NewLabel::named("area/cli")))).await;
    let refused = format!("{:#}", refused.unwrap_err());
    assert!(refused.contains("labels"), "{refused}");
    assert!(fixture.writes().is_empty());

    fixture.allow("direct").await;
    let created = (fixture.change(LabelChange::Create(NewLabel::named("area/cli")))).await;
    let LabelOutcome::Changed(created) = created.unwrap() else {
        panic!("proposed instead of creating the label");
    };
    assert_eq!(created.label.name, "area/cli");
    let described = LabelEdit {
        description: Some("The CLI".into()),
        ..LabelEdit::default()
    };
    fixture.change(edit("area/cli", described)).await.unwrap();
    assert_eq!(fixture.label("area/cli")["description"], "The CLI");
    assert_eq!(fixture.label("area/cli")["color"], "ededed");
}

#[tokio::test]
async fn an_approval_retried_after_its_write_finds_the_change_made() {
    let fixture = Fixture::new().await;
    fixture.allow("direct").await;
    (fixture.change(LabelChange::Create(NewLabel::named("type/bug"))))
        .await
        .unwrap();
    fixture.allow("propose").await;
    let rename = LabelEdit {
        name: Some("type/defect".into()),
        ..LabelEdit::default()
    };
    let request = fixture.propose(edit("type/bug", rename)).await;
    fixture.labels.lock().unwrap()[0]["name"] = json!("type/defect");

    let approved = fixture.approve(&request, Default::default()).await.unwrap();
    assert_eq!(approved.status, DecisionStatus::Approved);
    assert_eq!(fixture.writes().len(), 1, "{:?}", fixture.writes());
}

#[tokio::test]
async fn an_approval_retried_without_its_edits_makes_the_edited_change() {
    let fixture = Fixture::new().await;
    fixture.allow("propose").await;
    let request = (fixture.propose(LabelChange::Create(NewLabel::named("area/quay")))).await;
    fixture.lose_next_write.store(true, Ordering::SeqCst);
    let renamed = ProposalDecision {
        name: Some("area/dock".into()),
        ..ProposalDecision::default()
    };
    fixture.approve(&request, renamed).await.unwrap_err();
    assert_eq!(fixture.stored_result(&request).await, "area/dock");

    let approved = fixture.approve(&request, Default::default()).await.unwrap();
    assert_eq!(approved.status, DecisionStatus::Approved);
    let names: Vec<_> = (fixture.labels.lock().unwrap().iter())
        .map(|label| label["name"].clone())
        .collect();
    assert_eq!(names, [json!("area/dock")]);
}

#[tokio::test]
async fn a_refused_approver_name_leaves_the_proposal_as_the_agent_made_it() {
    let fixture = Fixture::new().await;
    fixture.allow("direct").await;
    let dock = NewLabel {
        description: "The dock".into(),
        ..NewLabel::named("area/dock")
    };
    fixture.change(LabelChange::Create(dock)).await.unwrap();
    fixture.allow("propose").await;
    let request = (fixture.propose(LabelChange::Create(NewLabel::named("area/quay")))).await;
    let renamed = ProposalDecision {
        name: Some("area/dock".into()),
        ..ProposalDecision::default()
    };
    fixture.approve(&request, renamed).await.unwrap_err();
    assert_eq!(fixture.status(&request).await, DecisionStatus::Pending);
    assert_eq!(fixture.stored_result(&request).await, "area/quay");

    let approved = fixture.approve(&request, Default::default()).await.unwrap();
    assert_eq!(approved.status, DecisionStatus::Approved);
    assert_eq!(fixture.label("area/quay")["color"], "ededed");
}
