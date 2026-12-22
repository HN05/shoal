use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use shoal_daemon_base::callers::{Access, Caller};
use shoal_forge::test_support::{Received, Reply, Server};
use shoal_forge_types::items::{action::Action, reference::ItemInput};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    links::pull_merge::QueueChange,
    protocol::{ItemContext, RepoTarget},
    space_names::SpaceSelector,
};
use shoal_refs::CommitId;

use crate::stand_in::fixture::Fixture;

const QUEUE: &str = "[merge]\nmethod = 'squash'\n[merge.queue]\nenabled = true\nchecks = ['ci']\n";

/// What the stub forge says of PR 1: whether it is a draft, which Forgejo
/// marks in its title, its labels, the heads its reads return in turn, the
/// last of which stays, and its timeline.
struct Pull {
    draft: bool,
    labels: Vec<String>,
    heads: Vec<&'static str>,
    timeline: Vec<Value>,
}

struct Queueing {
    fixture: Fixture,
    server: Server,
    space: SpaceId,
}

fn label_added(login: &str) -> Value {
    json!({"type": "label", "body": "1", "label": {"name": "merge"},
        "user": {"login": login}, "created_at": "2026-12-01T10:00:00Z"})
}

fn pushed(head: &str) -> Value {
    let body = json!({"commit_ids": [head]}).to_string();
    json!({"type": "pull_push", "body": body, "user": {"login": "owner"},
        "created_at": "2026-12-01T11:00:00Z"})
}

fn reply(pull: &Mutex<Pull>, received: &Received) -> Reply {
    let json = |body: Value| (200, Vec::new(), body.to_string().into_bytes());
    let line = received.line.as_str();
    let get = line.starts_with("GET ");
    if get && line.ends_with("/user") {
        let login = match received.header("authorization") {
            Some("token user") => "owner",
            _ => "agent-bot",
        };
        return json(json!({"login": login}));
    }
    if get && line.contains("/issues/1/timeline") {
        let first = !line.contains("page=") || line.contains("page=1&") || line.ends_with("page=1");
        let events = pull.lock().unwrap().timeline.clone();
        return json(Value::Array(if first { events } else { Vec::new() }));
    }
    if get && line.contains("/labels") && !line.contains("/issues/") {
        return json(json!([{"id": 7, "name": "merge", "exclusive": false, "color": "00aabb"}]));
    }
    if get && (line.ends_with("/pulls/1") || line.contains("/pulls/1?")) {
        let mut pull = pull.lock().unwrap();
        let head = match pull.heads.len() {
            1 => pull.heads[0],
            _ => pull.heads.remove(0),
        };
        let labels: Vec<Value> = (pull.labels.iter())
            .map(|name| json!({"id": 7, "name": name}))
            .collect();
        return json(json!({
            "number": 1, "title": if pull.draft { "WIP: Fix" } else { "Fix" },
            "state": "open", "merged": false,
            "head": {"ref": "topic", "sha": head, "repo": {"full_name": "team/repo"}},
            "base": {"ref": "main"}, "labels": labels,
        }));
    }
    if get {
        return json(json!([]));
    }
    if line.starts_with("PUT ") && line.ends_with("/issues/1/labels") {
        let body: Value = serde_json::from_str(&received.body).unwrap_or_default();
        let named = |label: &Value| match label {
            Value::String(name) => name.clone(),
            _ => "merge".to_owned(),
        };
        let labels: Vec<String> = (body["labels"].as_array().into_iter().flatten())
            .map(named)
            .collect();
        pull.lock().unwrap().labels = labels.clone();
        let listed: Vec<Value> = (labels.iter())
            .map(|name| json!({"id": 7, "name": name}))
            .collect();
        return json(Value::Array(listed));
    }
    (404, Vec::new(), br#"{"message": "Not Found"}"#.to_vec())
}

impl Queueing {
    async fn new(pull: Pull) -> Self {
        Self::on("forgejo", pull).await
    }

    async fn on(forge: &str, pull: Pull) -> Self {
        let pull = Arc::new(Mutex::new(pull));
        let server = Server::start(move |received| reply(&pull, received));
        let host = server.host.clone();
        let config = format!(
            "[machine.forges.\"{host}\"]\ntype = \"{forge}\"\n\
             user_token = \"user\"\nagent_token = \"agent\"\n"
        );
        let mut fixture = Fixture::new(&config).await;
        let checkout = fixture.checkout.clone();
        std::fs::write(checkout.join(".shoal.toml"), QUEUE).unwrap();
        shoal_core::test_support::commit(&checkout, ".shoal.toml");
        let origin = format!("http://{host}/team/repo");
        fixture.origin(&origin);
        fixture.fetched_default("HEAD");
        let space = fixture.workspace("workspace", "topic").await.id;
        Self {
            fixture,
            server,
            space,
        }
    }

    fn agent(&self) -> Caller {
        Caller {
            space_id: self.space.clone(),
            execution: None,
            granted: None,
            access: Access::Full,
            vouched: None,
            device: None,
        }
    }

    fn target(&self) -> RepoTarget {
        RepoTarget::from(ItemContext::space(SpaceSelector::id(&self.space)))
    }

    async fn merge(&self, action: Action) -> anyhow::Result<QueueChange> {
        let (target, agent) = (self.target(), self.agent());
        let input: ItemInput = "1".parse().unwrap();
        let (links, daemon) = (&self.fixture.links, &self.fixture.daemon);
        let merged = links.merge_pull(daemon, &target, Some(input), action, &agent);
        Ok(merged.await?.queue.expect("a queue repository queues"))
    }

    /// What an approval of `action` would bind, as the request names it.
    async fn bind(&self, action: &mut Action) -> anyhow::Result<String> {
        let (target, agent) = (self.target(), self.agent());
        let input: ItemInput = "1".parse().unwrap();
        let (links, daemon) = (&self.fixture.links, &self.fixture.daemon);
        (links.bind_merge(daemon, &target, Some(input), action, &agent)).await
    }

    /// Whether each label set the forge was told to keep holds the queue's
    /// label, once every write was such a set, sent with the user's token.
    fn label_sets(&self) -> Vec<bool> {
        let writes: Vec<Received> = (self.server.received().into_iter())
            .filter(|received| !received.line.starts_with("GET "))
            .collect();
        (writes.iter())
            .map(|write| {
                let line = &write.line;
                assert!(
                    line.starts_with("PUT ") && line.ends_with("/issues/1/labels"),
                    "{line}"
                );
                let token = write.header("authorization");
                assert_eq!(token, Some("token user"), "{line}");
                let body: Value = serde_json::from_str(&write.body).unwrap();
                (body["labels"].as_array().into_iter().flatten())
                    .any(|label| label == 7 || label == "merge")
            })
            .collect()
    }
}

fn merge_at(head: &str) -> Action {
    Action::Merge {
        method: None,
        message: None,
        delete_branch: false,
        head: Some(CommitId::from(head)),
    }
}

#[tokio::test]
async fn an_approved_merge_adds_the_label_with_the_users_login_and_merges_nothing() {
    let queueing = Queueing::new(Pull {
        draft: false,
        labels: Vec::new(),
        heads: vec!["c0ffee"],
        timeline: Vec::new(),
    })
    .await;
    assert_eq!(
        queueing.merge(merge_at("c0ffee")).await.unwrap(),
        QueueChange::Queued
    );
    assert_eq!(queueing.label_sets(), [true]);
}

#[tokio::test]
async fn a_label_the_queue_holds_at_the_current_head_stays() {
    let queueing = Queueing::new(Pull {
        draft: false,
        labels: vec!["merge".to_owned()],
        heads: vec!["c0ffee"],
        timeline: vec![label_added("owner")],
    })
    .await;
    assert_eq!(
        queueing.merge(merge_at("c0ffee")).await.unwrap(),
        QueueChange::Queued
    );
    assert_eq!(queueing.label_sets(), Vec::<bool>::new());
}

#[tokio::test]
async fn a_label_another_login_or_an_older_head_added_goes_on_again() {
    let timelines = [
        vec![label_added("agent-bot")],
        vec![label_added("owner"), pushed("c0ffee")],
    ];
    for timeline in timelines {
        let queueing = Queueing::new(Pull {
            draft: false,
            labels: vec!["merge".to_owned()],
            heads: vec!["c0ffee"],
            timeline,
        })
        .await;
        assert_eq!(
            queueing.merge(merge_at("c0ffee")).await.unwrap(),
            QueueChange::Queued
        );
        assert_eq!(queueing.label_sets(), [false, true]);
    }
}

#[tokio::test]
async fn cancelling_takes_the_label_off_with_the_users_login() {
    let queueing = Queueing::new(Pull {
        draft: false,
        labels: vec!["merge".to_owned()],
        heads: vec!["c0ffee"],
        timeline: vec![label_added("owner")],
    })
    .await;
    let change = queueing.merge(Action::CancelAutoMerge).await.unwrap();
    assert_eq!(change, QueueChange::Unqueued);
    assert_eq!(queueing.label_sets(), [false]);
}

#[tokio::test]
async fn a_push_while_the_label_goes_on_takes_it_off_again() {
    let queueing = Queueing::new(Pull {
        draft: false,
        labels: Vec::new(),
        heads: vec!["c0ffee", "c0ffee", "beef"],
        timeline: Vec::new(),
    })
    .await;
    let refused = queueing.merge(merge_at("c0ffee")).await.unwrap_err();
    assert!(
        format!("{refused:#}").contains("moved from c0ffee to beef"),
        "{refused:#}"
    );
    assert_eq!(queueing.label_sets(), [true, false]);
}

#[tokio::test]
async fn an_approval_to_queue_binds_the_head_once_the_queue_takes_the_pr() {
    let queueing = Queueing::new(Pull {
        draft: false,
        labels: Vec::new(),
        heads: vec!["c0ffee"],
        timeline: Vec::new(),
    })
    .await;
    let mut action = Action::Merge {
        method: None,
        message: None,
        delete_branch: false,
        head: None,
    };
    let subject = queueing.bind(&mut action).await.unwrap();
    assert!(
        subject.ends_with(" at c0ffee through the merge queue"),
        "{subject}"
    );
    assert_eq!(action.merge_head(), Some(&CommitId::from("c0ffee")));
}

#[tokio::test]
async fn a_pr_the_queue_refuses_is_refused_before_anyone_approves_it() {
    let queueing = Queueing::new(Pull {
        draft: true,
        labels: Vec::new(),
        heads: vec!["c0ffee"],
        timeline: Vec::new(),
    })
    .await;
    let refused = queueing.bind(&mut merge_at("c0ffee")).await.unwrap_err();
    assert!(format!("{refused:#}").contains("is a draft"), "{refused:#}");
    let mut cancel = Action::CancelAutoMerge;
    queueing.bind(&mut cancel).await.unwrap();
}

#[tokio::test]
async fn a_forge_that_cannot_run_the_queue_queues_nothing() {
    let queueing = Queueing::on(
        "github",
        Pull {
            draft: false,
            labels: Vec::new(),
            heads: vec!["c0ffee"],
            timeline: Vec::new(),
        },
    )
    .await;
    let refused = queueing.merge(merge_at("c0ffee")).await.unwrap_err();
    let refused = format!("{refused:#}");
    assert!(
        refused.starts_with("the merge queue cannot run on GitHub"),
        "{refused}"
    );
    let refused = queueing.bind(&mut merge_at("c0ffee")).await.unwrap_err();
    assert!(
        format!("{refused:#}").contains("cannot run on GitHub"),
        "{refused:#}"
    );
    assert_eq!(queueing.server.received().len(), 0);
}
