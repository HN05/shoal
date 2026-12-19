use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use serde_json::{Value, json};
use shoal_forge::test_support::{Received, Reply, Server};
use shoal_forge_types::conventions::labels::change::{LabelColor, LabelEdit, NewLabel};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    approvals::{ApprovalRequest, DecisionStatus, ProposalDecision, ProposedLabelChange},
    links::label::{DeletionStep, LabelChange, LabelDeletion, LabelOutcome, PlannedDeletion},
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
/// list, create, edit and delete, and the counts of open issues and PRs its
/// GraphQL API reports for every label. While `lose_next_write` is set, the
/// server makes the next write and replies with an error.
fn label_server(
    labels: Arc<Mutex<Vec<Value>>>,
    uses: Arc<Mutex<Value>>,
    lose_next_write: Arc<AtomicBool>,
) -> Server {
    Server::start(move |received| {
        if is_count(received) {
            let data = json!({"data": {"repository": {"label": *uses.lock().unwrap()}}});
            return (200, Vec::new(), data.to_string().into());
        }
        let reply = answer(&labels, received);
        let write = !received.line.starts_with("GET ");
        if write && lose_next_write.swap(false, Ordering::SeqCst) {
            return (500, Vec::new(), "{}".into());
        }
        reply
    })
}

fn is_count(received: &Received) -> bool {
    received.line.starts_with("POST ") && received.line.contains("graphql")
}

/// GitHub's label connections counting `issues` open issues and `prs` open
/// PRs.
fn counted(issues: u64, prs: u64) -> Value {
    json!({"issues": {"totalCount": issues}, "pullRequests": {"totalCount": prs}})
}

fn answer(labels: &Mutex<Vec<Value>>, received: &Received) -> Reply {
    let mut labels = labels.lock().unwrap();
    let body: Value = serde_json::from_str(&received.body).unwrap_or(Value::Null);
    let (method, path) = received.line.split_once(' ').unwrap();
    let path = path.split(['?', ' ']).next().unwrap();
    let reply = |label: &Value| (200, Vec::new(), label.to_string().into());
    match (method, path.split_once("/labels")) {
        ("DELETE", Some((_, name))) => {
            let name = name.trim_start_matches('/').replace("%2F", "/");
            labels.retain(|label| label["name"] != name.as_str());
            (204, Vec::new(), Vec::new())
        }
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
    uses: Arc<Mutex<Value>>,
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
        let uses = Arc::new(Mutex::new(counted(0, 0)));
        let lose_next_write = Arc::<AtomicBool>::default();
        let server = label_server(labels.clone(), uses.clone(), lose_next_write.clone());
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
            uses,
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
        stored
            .proposed_label()
            .unwrap()
            .result
            .clone()
            .unwrap()
            .name
    }

    fn writes(&self) -> Vec<(String, Value)> {
        (self.server.received().into_iter())
            .filter(|received| !received.line.starts_with("GET ") && !is_count(received))
            .map(|received| {
                let body = serde_json::from_str(&received.body).unwrap_or(Value::Null);
                (received.line, body)
            })
            .collect()
    }

    async fn delete(&self, step: DeletionStep) -> anyhow::Result<LabelDeletion> {
        let manager = &self.manager;
        (manager.links)
            .delete_label(&**manager, &self.target, step, &self.caller)
            .await
    }

    async fn plan(&self, name: &str) -> PlannedDeletion {
        let step = DeletionStep::Plan { name: name.into() };
        match self.delete(step).await.unwrap() {
            LabelDeletion::Planned(planned) => planned,
            outcome => panic!("not planned: {outcome:?}"),
        }
    }

    async fn propose_deletion(&self, name: &str) -> ApprovalRequest {
        let step = DeletionStep::Plan { name: name.into() };
        match self.delete(step).await.unwrap() {
            LabelDeletion::Proposed(proposed) => *proposed.proposed,
            outcome => panic!("not proposed: {outcome:?}"),
        }
    }

    /// Give the repository the label `name` as the user, outside Shoal.
    fn add_label(&self, name: &str) {
        let mut labels = self.labels.lock().unwrap();
        let id = labels.len() + 1;
        labels.push(json!({"id": id, "name": name, "color": "d73a4a", "description": ""}));
    }

    fn names(&self) -> Vec<String> {
        let labels = self.labels.lock().unwrap();
        let names = labels
            .iter()
            .map(|label| label["name"].as_str().unwrap().to_owned());
        names.collect()
    }

    fn deletes(&self) -> usize {
        let writes = self.writes().into_iter();
        writes
            .filter(|(line, _)| line.starts_with("DELETE "))
            .count()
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

#[tokio::test]
async fn a_direct_deletion_deletes_only_the_plan_the_caller_confirms() {
    let fixture = Fixture::new().await;
    fixture.allow("direct").await;
    fixture.add_label("type/bug");
    *fixture.uses.lock().unwrap() = counted(3, 1);

    let planned = fixture.plan("type/bug").await;
    assert_eq!(
        (planned.plan.uses.open_issues, planned.plan.uses.open_prs),
        (3, 1)
    );
    assert!(planned.repository.ends_with("/team/repo"), "{planned:?}");
    assert_eq!(fixture.deletes(), 0);

    let confirmed = DeletionStep::Confirm { plan: planned.plan };
    let deleted = fixture.delete(confirmed).await.unwrap();
    assert!(matches!(deleted, LabelDeletion::Deleted(_)), "{deleted:?}");
    assert_eq!(fixture.deletes(), 1);
    let manager = &fixture.manager;
    let listed = (manager.links)
        .labels(&**manager, &fixture.target, &fixture.caller)
        .await
        .unwrap();
    assert!(listed.is_empty(), "{listed:?}");
}

#[tokio::test]
async fn a_confirmed_plan_whose_label_or_counts_changed_deletes_nothing() {
    let fixture = Fixture::new().await;
    fixture.allow("direct").await;
    fixture.add_label("type/bug");
    let planned = fixture.plan("type/bug").await;

    *fixture.uses.lock().unwrap() = counted(0, 1);
    let confirmed = DeletionStep::Confirm {
        plan: planned.plan.clone(),
    };
    let refused = format!("{:#}", fixture.delete(confirmed).await.unwrap_err());
    assert!(
        refused.contains("0 open issues and 1 open PR now"),
        "{refused}"
    );
    assert!(refused.contains("so Shoal deleted nothing"), "{refused}");

    *fixture.uses.lock().unwrap() = counted(0, 0);
    fixture.labels.lock().unwrap()[0]["color"] = json!("0052cc");
    let confirmed = DeletionStep::Confirm { plan: planned.plan };
    let refused = format!("{:#}", fixture.delete(confirmed).await.unwrap_err());
    assert!(
        refused.contains("changed, went or was replaced"),
        "{refused}"
    );
    assert_eq!(fixture.deletes(), 0);
    assert_eq!(fixture.names(), ["type/bug"]);
}

#[tokio::test]
async fn a_label_whose_uses_the_forge_cannot_count_has_no_deletion_plan() {
    let fixture = Fixture::new().await;
    fixture.allow("propose").await;
    fixture.add_label("type/bug");
    *fixture.uses.lock().unwrap() = json!({"issues": {"totalCount": 2}, "pullRequests": {}});

    let step = DeletionStep::Plan {
        name: "type/bug".into(),
    };
    let refused = format!("{:#}", fixture.delete(step).await.unwrap_err());
    assert!(refused.contains("did not count"), "{refused}");
    let manager = &fixture.manager;
    let pending = (manager.coordination.approval_requests(&**manager, None))
        .await
        .unwrap();
    assert!(pending.is_empty(), "{pending:?}");
    assert_eq!(fixture.deletes(), 0);
}

#[tokio::test]
async fn approving_a_proposed_deletion_deletes_the_label_once() {
    let fixture = Fixture::new().await;
    fixture.allow("propose").await;
    fixture.add_label("type/bug");
    *fixture.uses.lock().unwrap() = counted(2, 0);

    let request = fixture.propose_deletion("type/bug").await;
    let Some(ProposedLabelChange::Delete(plan)) =
        request.proposed_label().map(|label| &label.change)
    else {
        panic!("not a deletion: {request:?}");
    };
    assert_eq!(plan.uses.open_issues, 2);
    assert_eq!(fixture.deletes(), 0);

    let renamed = ProposalDecision {
        name: Some("type/defect".into()),
        ..ProposalDecision::default()
    };
    let refused = format!(
        "{:#}",
        fixture.approve(&request, renamed).await.unwrap_err()
    );
    assert!(
        refused.contains("approve or deny it as proposed"),
        "{refused}"
    );
    assert_eq!(fixture.status(&request).await, DecisionStatus::Pending);

    let approved = fixture.approve(&request, Default::default()).await.unwrap();
    assert_eq!(approved.status, DecisionStatus::Approved);
    assert_eq!(fixture.deletes(), 1);
    assert!(fixture.names().is_empty(), "{:?}", fixture.names());
    fixture
        .approve(&request, Default::default())
        .await
        .unwrap_err();
    assert_eq!(fixture.deletes(), 1);
}

#[tokio::test]
async fn a_proposed_deletion_whose_counts_changed_is_outdated_and_denial_deletes_nothing() {
    let fixture = Fixture::new().await;
    fixture.allow("propose").await;
    fixture.add_label("type/bug");
    let request = fixture.propose_deletion("type/bug").await;
    *fixture.uses.lock().unwrap() = counted(1, 0);
    let refused = format!(
        "{:#}",
        fixture
            .approve(&request, Default::default())
            .await
            .unwrap_err()
    );
    assert!(refused.contains("outdated"), "{refused}");
    assert_eq!(fixture.status(&request).await, DecisionStatus::Outdated);

    let request = fixture.propose_deletion("type/bug").await;
    let manager = &fixture.manager;
    let denied = (manager.coordination)
        .decide_approval(
            &**manager,
            request.number,
            false,
            None,
            Default::default(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(denied.status, DecisionStatus::Denied);
    assert_eq!(fixture.deletes(), 0);
    assert_eq!(fixture.names(), ["type/bug"]);
}
