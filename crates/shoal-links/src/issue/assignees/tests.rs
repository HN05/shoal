use shoal_daemon_base::callers::Caller;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use shoal_core::test_support::{git, global_config, repository};
use shoal_forge::test_support::Server;
use shoal_protocol::{
    model::{Actor, Workspace},
    space_names::SpaceSelector,
};

use crate::{
    Links,
    issue::Assignment,
    stand_in::{StandIn, StandInRecords, ready_marks::Unmarked, record, service_over},
};

/// Shoal's assignments as records keep them.
pub(super) fn assignments() -> Vec<super::StoredAssignment> {
    vec![super::StoredAssignment {
        url: "https://forge.example/team/repo/issues/12".to_owned(),
        login: "Octocat".to_owned(),
    }]
}

/// The config that assigns the user's own login.
pub(in crate::issue) const USER: &str = "[issue]\nassign = \"user\"\n";

/// The forge host's setting that gives the agent account a token.
pub(in crate::issue) const AGENT_TOKEN: &str = "agent_token = \"agent\"\n";

/// Which assignee edits the scripted forge refuses.
#[derive(Clone, Copy, PartialEq)]
enum Refuse {
    Nothing,
    Adding,
}

/// A Forgejo repository `team/repo` whose open issue 7 starts with the
/// `assignees` and changes them as edits say, unless it refuses them, where
/// the user's token signs in as `shoal-user` and the agent's as
/// `shoal-agent`, and the links' service over a workspace whose origin it
/// is, under `config`.
pub(in crate::issue) struct Fixture {
    _root: tempfile::TempDir,
    pub(in crate::issue) links: Arc<Links>,
    pub(in crate::issue) daemon: StandIn,
    pub(in crate::issue) server: Server,
    pub(in crate::issue) workspace: Workspace,
    assignees: Arc<Mutex<Vec<Value>>>,
    refuse: Arc<Mutex<Refuse>>,
}

impl Fixture {
    async fn new(assignees: &[&str], config: &str) -> Self {
        Self::start(assignees, config, "").await
    }

    /// [`Self::new`] with the forge host's `settings` beside the user's
    /// token.
    pub(in crate::issue) async fn start(assignees: &[&str], config: &str, settings: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let store = shoal_store::test_support::unsynced_store_with(
            root.path().join("state.db"),
            crate::migrations::TESTED,
        )
        .await
        .unwrap();
        let path = repository(root.path(), "repo");
        let workspace = shoal_protocol::test_support::workspace("workspace", "repo", "fix", &path);
        record(&store, &workspace).await;
        let refuse = Arc::new(Mutex::new(Refuse::Nothing));
        let assignees = Arc::new(Mutex::new(logins(assignees)));
        let server = issue_forge(assignees.clone(), refuse.clone());
        let host = &server.host;
        let text = format!(
            "{config}\n[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n{settings}"
        );
        let origin = format!("http://{host}/team/repo");
        git(&path, &["remote", "add", "origin", &origin]);
        // Unlinking an issue forgets the ready marks its space holds on it.
        let records = StandInRecords {
            ready_marks: Box::new(Unmarked),
            ..StandInRecords::default()
        };
        let links = service_over(root.path(), store, &text, records);
        let daemon = StandIn {
            workspaces: vec![workspace.clone()],
            config: Some(global_config(&text)),
            ..StandIn::default()
        };
        Self {
            _root: root,
            links,
            daemon,
            server,
            workspace,
            assignees,
            refuse,
        }
    }

    /// Make `logins` the issue's assignees, as another Shoal or person does.
    fn assign_elsewhere(&self, logins: &[&str]) {
        *self.assignees.lock().unwrap() = self::logins(logins);
    }

    /// Refuse the assignee edits of `change` from now on.
    fn refuse(&self, change: Refuse) {
        *self.refuse.lock().unwrap() = change;
    }

    /// Link issue 7 to the workspace as assigned by `assigner`.
    async fn link_as(&self, assigner: Actor) -> Vec<String> {
        let selector = SpaceSelector::id(&self.workspace.id);
        let issue = "7".parse().unwrap();
        let linked =
            self.links
                .set_issue(&self.daemon, &selector, &issue, Assignment::sole(assigner));
        linked.await.unwrap()
    }

    /// Link issue 7 to the workspace as the user's terminal does.
    pub(in crate::issue) async fn link(&self) -> Vec<String> {
        self.link_as(Actor::User).await
    }

    pub(in crate::issue) async fn unlink(&self) -> Vec<String> {
        let selector = SpaceSelector::id(&self.workspace.id);
        let unlinked = self.links.clear_issue(&self.daemon, &selector, None);
        unlinked.await.unwrap()
    }

    /// The token of each assignee edit the forge received, in order.
    pub(in crate::issue) fn change_tokens(&self) -> Vec<String> {
        let received = self.server.received();
        (received.iter())
            .filter(|request| request.line.starts_with("PATCH"))
            .map(|request| request.header("Authorization").unwrap().to_owned())
            .collect()
    }

    /// Each set of assignees the forge was asked to change to, in order.
    pub(in crate::issue) fn changes(&self) -> Vec<Value> {
        let received = self.server.received();
        (received.iter())
            .filter(|request| request.line.starts_with("PATCH"))
            .map(|request| {
                serde_json::from_str::<Value>(&request.body).unwrap()["assignees"].clone()
            })
            .collect()
    }
}

/// The scripted forge whose issue 7 has `assigned`, refusing the edits
/// `refuse` names.
fn issue_forge(assigned: Arc<Mutex<Vec<Value>>>, refuse: Arc<Mutex<Refuse>>) -> Server {
    Server::start(move |request| {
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
                let adding = edited.len() > current.len();
                if adding && *refuse.lock().unwrap() == Refuse::Adding {
                    return (403, Vec::new(), r#"{"message":"forbidden"}"#.into());
                }
                *current = logins(&edited);
                json!({})
            }
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    })
}

fn logins(names: &[&str]) -> Vec<Value> {
    (names.iter())
        .map(|login| json!({"login": login}))
        .collect()
}

#[tokio::test]
async fn linking_assigns_the_account_once() {
    let fixture = Fixture::new(&[], USER).await;
    assert!(fixture.link().await.is_empty());
    assert_eq!(fixture.changes(), [json!(["shoal-user"])]);
    // Linking it again assigns nothing more.
    assert!(fixture.link().await.is_empty());
    assert_eq!(fixture.changes().len(), 1);
}

#[tokio::test]
async fn unlinking_takes_back_the_assignee_shoal_added() {
    let fixture = Fixture::new(&["ann"], USER).await;
    fixture.link().await;
    assert!(fixture.unlink().await.is_empty());
    assert_eq!(
        fixture.changes(),
        [json!(["ann", "shoal-user"]), json!(["ann"])]
    );
}

#[tokio::test]
async fn an_assignee_shoal_did_not_add_stays() {
    let fixture = Fixture::new(&["shoal-user"], USER).await;
    fixture.link().await;
    fixture.unlink().await;
    assert!(fixture.changes().is_empty());
}

#[tokio::test]
async fn linking_an_issue_others_are_assigned_names_them() {
    let fixture = Fixture::new(&["ann", "bob"], USER).await;
    let warnings = fixture.link().await;
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("ann, bob"), "{warnings:?}");
    assert_eq!(fixture.changes(), [json!(["ann", "bob", "shoal-user"])]);
}

#[tokio::test]
async fn a_scoped_relink_checks_its_related_items_as_links_do() {
    use shoal_protocol::model::{LinkedItem, SpaceLinks};
    let fixture = Fixture::new(&[], USER).await;
    let elsewhere = LinkedItem {
        url: "https://github.com/other/repo/issues/9".parse().unwrap(),
        title: None,
    };
    let carried = SpaceLinks {
        related: vec![elsewhere],
        ..Default::default()
    };
    let id = &fixture.workspace.id;
    let related = || {
        let linked = crate::linked::space_links(&fixture.links.store.state(), id);
        linked.unwrap().related.len()
    };
    let caller = Caller::of_space(id.clone());
    let warnings = (fixture.links).relink_space(&fixture.daemon, id, &carried, &caller);
    let warnings = warnings.await;
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(related(), 0);
    // The user's relink, as a restore makes, records it as it was.
    let relinked = (fixture.links).relink_space(&fixture.daemon, id, &carried, Caller::root());
    assert!(relinked.await.is_empty());
    assert_eq!(related(), 1);
}

#[tokio::test]
async fn a_refused_assignment_warns_and_keeps_the_link() {
    let fixture = Fixture::new(&[], USER).await;
    fixture.refuse(Refuse::Adding);
    let warnings = fixture.link().await;
    assert!(warnings[0].contains("forbidden"), "{warnings:?}");
    // Linking it again tries again.
    let warnings = fixture.link().await;
    assert!(warnings[0].contains("forbidden"), "{warnings:?}");
    let registrations = fixture.links.issue_registrations(&fixture.workspace.id);
    assert_eq!(registrations.await.unwrap().len(), 1);
}

#[tokio::test]
async fn an_agents_assignment_adds_the_users_login() {
    let fixture = Fixture::start(&[], USER, AGENT_TOKEN).await;
    let warnings = fixture.link_as(Actor::Agent).await;
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(fixture.change_tokens(), ["token user"]);
}

#[tokio::test]
async fn assigning_off_leaves_assignees_alone() {
    let fixture = Fixture::new(&[], "[issue]\nassign = \"none\"\n").await;
    assert!(fixture.link().await.is_empty());
    fixture.unlink().await;
    // Only the watch's first read of the issue.
    let lines: Vec<_> = (fixture.server.received().into_iter())
        .map(|request| request.line)
        .collect();
    assert!(
        lines.iter().all(|line| line.starts_with("GET ")),
        "{lines:?}"
    );
}

#[tokio::test]
async fn a_scoped_relink_takes_on_no_assignment() {
    use shoal_forge_types::items::reference::ItemRef;
    use shoal_protocol::model::{IssueAssignee, LinkedItem, SpaceLinks};
    let fixture = Fixture::new(&["shoal-user"], USER).await;
    // The links of a space whose issue 7 has the user's login, which Shoal
    // added.
    let url: ItemRef = format!("http://{}/team/repo/issues/7", fixture.server.host)
        .parse()
        .unwrap();
    let carried = SpaceLinks {
        issues: vec![LinkedItem {
            url: url.clone(),
            title: None,
        }],
        assignees: vec![IssueAssignee {
            url,
            account: Actor::User,
            added: true,
        }],
        ..Default::default()
    };
    let caller = shoal_daemon_base::callers::Caller::of_space(fixture.workspace.id.clone());
    let warnings =
        (fixture.links).relink_space(&fixture.daemon, &fixture.workspace.id, &carried, &caller);
    let warnings = warnings.await;
    assert!(warnings.is_empty(), "{warnings:?}");
    // The login was there already and the claim was ignored, so nothing
    // takes it back.
    fixture.unlink().await;
    assert!(fixture.changes().is_empty());
}

/// A fixture whose agent account has a token, assigning it by default.
async fn agents() -> Fixture {
    agents_with(&[], "").await
}

/// A fixture whose agent account has a token, whose issue starts with
/// `assignees`, under `config`.
async fn agents_with(assignees: &[&str], config: &str) -> Fixture {
    Fixture::start(assignees, config, AGENT_TOKEN).await
}

#[tokio::test]
async fn an_agents_assignment_puts_the_agent_account_on() {
    let fixture = agents_with(&["ann"], "").await;
    let warnings = fixture.link_as(Actor::Agent).await;
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("ann"), "{warnings:?}");
    assert_eq!(fixture.changes(), [json!(["ann", "shoal-agent"])]);
    assert_eq!(fixture.change_tokens(), ["token agent"]);
}

#[tokio::test]
async fn the_users_assignment_names_the_other_assignees_before_an_agent_works_it() {
    let fixture = agents_with(&["ann"], "").await;
    let warnings = fixture.link().await;
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("ann"), "{warnings:?}");
    assert!(fixture.changes().is_empty());
}

#[tokio::test]
async fn the_user_hears_nothing_of_their_own_assignment() {
    let fixture = agents_with(&["shoal-user"], "").await;
    let warnings = fixture.link_as(Actor::Agent).await;
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(fixture.changes(), [json!(["shoal-user", "shoal-agent"])]);
}

#[tokio::test]
async fn the_users_assignment_to_a_space_without_an_agent_assigns_nobody() {
    let fixture = agents().await;
    assert!(fixture.link().await.is_empty());
    assert!(fixture.changes().is_empty());
}

#[tokio::test]
async fn both_assigns_the_user_and_the_agent_and_takes_both_back() {
    let fixture = agents_with(&[], "[issue]\nassign = \"both\"\n").await;
    assert!(fixture.link_as(Actor::Agent).await.is_empty());
    fixture.unlink().await;
    let changes = [
        json!(["shoal-user"]),
        json!(["shoal-user", "shoal-agent"]),
        json!(["shoal-agent"]),
        json!([]),
    ];
    assert_eq!(fixture.changes(), changes);
}

#[tokio::test]
async fn under_user_the_agent_account_is_never_assigned() {
    let fixture = agents_with(&[], USER).await;
    fixture.link_as(Actor::Agent).await;
    assert_eq!(fixture.change_tokens(), ["token user"]);
}

#[tokio::test]
async fn the_agent_account_another_shoal_took_off_goes_back_on() {
    let fixture = agents().await;
    fixture.link_as(Actor::Agent).await;
    let poll = || fixture.links.poll_linked_item_activity(&fixture.daemon);
    poll().await.unwrap();
    fixture.assign_elsewhere(&[]);
    poll().await.unwrap();
    fixture.links.settle_requested_agents(&fixture.daemon).await;
    assert_eq!(
        fixture.changes(),
        [json!(["shoal-agent"]), json!(["shoal-agent"])]
    );
}

#[tokio::test]
async fn a_relinked_agents_assignment_puts_the_agent_account_on_again() {
    use shoal_forge_types::items::reference::ItemRef;
    use shoal_protocol::model::{IssueAssignee, LinkedItem, SpaceLinks};
    let fixture = agents().await;
    let url: ItemRef = format!("http://{}/team/repo/issues/7", fixture.server.host)
        .parse()
        .unwrap();
    let carried = SpaceLinks {
        issues: vec![LinkedItem {
            url: url.clone(),
            title: None,
        }],
        assignees: vec![IssueAssignee {
            url,
            account: Actor::Agent,
            added: false,
        }],
        ..Default::default()
    };
    let id = &fixture.workspace.id;
    let warnings = fixture
        .links
        .relink_space(&fixture.daemon, id, &carried, Caller::root());
    let warnings = warnings.await;
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(fixture.change_tokens(), ["token agent"]);
}

#[tokio::test]
async fn an_agent_starting_puts_the_agent_account_on_and_exiting_takes_it_off() {
    let fixture = agents().await;
    fixture.link().await;
    let (agents, id) = (&fixture.daemon.agents, &fixture.workspace.id);
    let settle = || fixture.links.settle_agent_assignees(&fixture.daemon, id);
    agents.lock().unwrap().insert(id.clone());
    settle().await;
    assert_eq!(fixture.changes(), [json!(["shoal-agent"])]);
    agents.lock().unwrap().remove(id);
    settle().await;
    assert_eq!(fixture.changes(), [json!(["shoal-agent"]), json!([])]);
}

/// Record a watch's read of issue 7 with `assignees`, `seconds` from now,
/// returning the updates it reports.
async fn observe_issue(
    fixture: &Fixture,
    assignees: &[&str],
    seconds: u64,
) -> Vec<shoal_forge_types::updates::Update> {
    use shoal_forge_types::items::link::Selection;
    let url = format!("http://{}/team/repo/issues/7", fixture.server.host);
    let record = json!({"comments": {}, "checks": {}, "conflict": null, "errors": {},
        "details": {"title": "Bug", "body": "", "labels": [], "assignees": assignees}});
    let open = Some(shoal_forge_types::updates::SnapshotState::Open);
    let snapshot = serde_json::from_value::<shoal_forge::updates::Snapshot>(record)
        .unwrap()
        .with_state(open);
    let at = shoal_protocol::time::UnixTime::now() + std::time::Duration::from_secs(seconds);
    let (all, report) = (
        Selection::default(),
        crate::wait::branch_report::BranchReport::Conflicts,
    );
    let start = fixture.links.poll_start_at(at);
    let id = &fixture.workspace.id;
    let observations = vec![(url, snapshot)];
    let recorded =
        (fixture.links).record_observed(&fixture.daemon, id, observations, &all, report, start);
    recorded.await.unwrap()
}

#[tokio::test]
async fn the_agent_account_an_agents_start_puts_on_is_the_spaces_own_change() {
    use shoal_forge_types::updates::UpdateKind;
    let fixture = agents().await;
    fixture.link().await;
    assert!(observe_issue(&fixture, &[], 1).await.is_empty());
    let id = &fixture.workspace.id;
    fixture.daemon.agents.lock().unwrap().insert(id.clone());
    fixture
        .links
        .settle_agent_assignees(&fixture.daemon, id)
        .await;
    assert_eq!(fixture.changes(), [json!(["shoal-agent"])]);
    let own = observe_issue(&fixture, &["shoal-agent"], 2).await;
    assert!(own.is_empty(), "{own:?}");
    let updates = observe_issue(&fixture, &["shoal-agent", "ann"], 3).await;
    let [edited] = &updates[..] else {
        panic!("{updates:?}");
    };
    assert_eq!(edited.kind, UpdateKind::Edited);
    assert!(edited.message.contains("ann"), "{}", edited.message);
}

#[tokio::test]
async fn a_poll_while_shoal_changes_an_issues_assignees_reports_none_of_it() {
    use shoal_forge_types::updates::UpdateKind;
    let fixture = agents().await;
    fixture.link().await;
    assert!(observe_issue(&fixture, &[], 1).await.is_empty());
    let url = format!("http://{}/team/repo/issues/7", fixture.server.host);
    let changing = fixture.links.claim_assignee_change(&url).await.unwrap();
    // It may read the change before Shoal records it.
    let read = observe_issue(&fixture, &["shoal-agent"], 2).await;
    assert!(read.is_empty(), "{read:?}");
    changing.release().await.unwrap();
    // A change Shoal never recorded is someone else's.
    let updates = observe_issue(&fixture, &["shoal-agent"], 3).await;
    let [edited] = &updates[..] else {
        panic!("{updates:?}");
    };
    assert_eq!(edited.kind, UpdateKind::Edited);
    assert!(edited.message.contains("shoal-agent"), "{}", edited.message);
}
