//! Sessions against a test daemon, as `shoal rpc` serves its clients.
use std::{collections::HashMap, sync::Mutex};

use jsonschema::Draft;
use shoal_core::test_support::git;
use shoal_daemon::test_daemon::{TestDaemon, configure};
use shoal_http::test_support::Server;
use shoal_protocol::{model::Workspace, space_names::SpaceSelector};

use super::*;

mod agents;
mod branches;
mod checkpoints;
mod ci;
mod config;
mod demos;
mod diffs;
mod files;
mod forge;
mod labels;
mod logs;
mod machines;
mod network;
mod prs;
mod reactions;
mod removals;
mod repositories;
mod reviews;
mod skills;
mod space_edits;
mod status;
mod stopping;
mod triggers;
mod worktrees;

struct Fixture {
    daemon: TestDaemon,
    workspace: Workspace,
}

impl Fixture {
    async fn start() -> Self {
        let daemon = TestDaemon::start().await;
        let workspace = daemon.workspace("first").await;
        Self { daemon, workspace }
    }

    fn user(&self) -> Connector {
        Connector {
            paths: self.daemon.manager.paths.clone(),
            scope: None,
        }
    }

    async fn agent(&self, workspace: &Workspace) -> Connector {
        self.user().scope(self.daemon.scope_token(workspace).await)
    }

    async fn client(&self, connector: Connector) -> Client {
        let mut client = Client::connect(connector);
        client.initialize().await;
        client
    }

    fn space(&self) -> String {
        SpaceSelector::Number(self.workspace.number).to_string()
    }

    /// A request on the first line of a file in the workspace's worktree,
    /// which the user opens with the workspace.
    async fn open_request(&self, client: &mut Client) -> Value {
        let path = self.workspace.repository.worktree.path.join("notes.md");
        std::fs::write(&path, "Handle empty input\n").unwrap();
        let params = json!({
            "name": "Handle empty input",
            "kind": "request",
            "to": self.space(),
            "body": "Return early on empty input.",
            "code": [{"path": path}],
        });
        let thread = client.result("shoal/threads/open", params).await;
        conforms(&thread, "shoal/threads/open");
        thread
    }
}

impl Client {
    /// The next notification, keeping responses that come first.
    async fn notification(&mut self) -> Value {
        while self.notifications.is_empty() {
            let message = self.receive().await;
            self.keep(message);
        }
        self.notifications.pop_front().unwrap()
    }
}

fn conforms(value: &Value, method: &str) {
    let catalog = Catalog::build();
    let mut schema = catalog.method(method).unwrap().result.clone();
    schema["components"] = json!({"schemas": catalog.definitions});
    let validator = jsonschema::options()
        .with_draft(Draft::Draft7)
        .build(&schema)
        .unwrap();
    let violations: Vec<String> = (validator.iter_errors(value))
        .map(|error| format!("{error} at {}", error.instance_path()))
        .collect();
    assert!(
        violations.is_empty(),
        "{method}: {violations:#?}\n{value:#}"
    );
}

fn selector(thread: &Value) -> String {
    thread["selector"].as_str().unwrap().to_owned()
}

fn last_post_id(thread: &Value) -> String {
    let posts = thread["posts"].as_array().unwrap();
    posts.last().unwrap()["id"].as_str().unwrap().to_owned()
}

/// The next update of the subscription `id` that `matches`.
async fn update_where(client: &mut Client, id: &Value, matches: impl Fn(&Value) -> bool) -> Value {
    loop {
        let notification = client.notification().await;
        assert_eq!(
            notification["method"], "shoal/subscriptions/update",
            "{notification}"
        );
        let params = &notification["params"];
        if params["subscription"] == *id && matches(&params["update"]) {
            return params["update"].clone();
        }
    }
}

fn thread_changed(selector: String, posts: usize) -> impl Fn(&Value) -> bool {
    move |update| {
        let record = &update["record"];
        update["kind"] == "changed"
            && record["kind"] == "thread"
            && record["record"]["selector"] == json!(selector)
            && record["record"]["posts"]
                .as_array()
                .is_some_and(|all| all.len() == posts)
    }
}

#[tokio::test]
async fn a_client_lists_spaces_opens_a_request_on_code_follows_it_and_replies() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;
    let mut agent = fixture
        .client(fixture.agent(&fixture.workspace).await)
        .await;

    let spaces = user.result("shoal/spaces/list", json!({})).await;
    conforms(&spaces, "shoal/spaces/list");
    let numbers: Vec<&Value> = spaces
        .as_array()
        .unwrap()
        .iter()
        .map(|space| &space["number"])
        .collect();
    assert!(
        numbers.contains(&&json!(fixture.workspace.number.get())),
        "{spaces:#}"
    );

    let subscribed = user
        .result(
            "shoal/subscriptions/subscribe",
            json!({"topics": ["threads"]}),
        )
        .await;
    let id = subscribed["subscription"].clone();
    let snapshot = update_where(&mut user, &id, |update| update["kind"] == "snapshot").await;
    assert_eq!(snapshot["resynced"], false);

    let thread = fixture.open_request(&mut user).await;
    let thread = selector(&thread);
    update_where(&mut user, &id, thread_changed(thread.clone(), 1)).await;

    let reply = json!({"thread": thread, "text": "Done in the next commit."});
    let replied = agent.result("shoal/threads/post", reply).await;
    conforms(&replied, "shoal/threads/post");
    let update = update_where(&mut user, &id, thread_changed(thread.clone(), 2)).await;
    assert_eq!(
        update["record"]["record"]["posts"][1]["text"],
        "Done in the next commit."
    );

    let answer = json!({"thread": thread, "text": "Thanks!"});
    let answered = user.result("shoal/threads/post", answer).await;

    assert_eq!(answered["posts"].as_array().unwrap().len(), 3);
    let edits = user
        .result("shoal/edits/list", json!({"space": fixture.space()}))
        .await;
    conforms(&edits, "shoal/edits/list");
}

#[tokio::test]
async fn calls_answer_while_a_subscription_sends_its_updates() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let subscribe = user
        .request(
            "shoal/subscriptions/subscribe",
            json!({"topics": ["spaces", "threads"]}),
        )
        .await;
    let first = user.request("shoal/spaces/list", json!({})).await;
    let second = user
        .request("shoal/threads/list", json!({"state": "all"}))
        .await;
    let third = user.request("shoal/agents/list", json!({})).await;
    let mut answered = Vec::new();
    let mut subscription = None;
    while answered.len() < 4 {
        let message = user.receive().await;
        if let Some(id) = message["id"].as_i64() {
            assert!(message.get("result").is_some(), "{message}");
            if id == subscribe {
                subscription = Some(message["result"]["subscription"].clone());
            }
            answered.push(id);
        } else {
            let named = &message["params"]["subscription"];
            assert_eq!(
                Some(named),
                subscription.as_ref(),
                "an update came before its reply: {message}"
            );
            user.notifications.push_back(message);
        }
    }
    let id = subscription.unwrap();
    fixture.daemon.workspace("second").await;
    let listed = user.request("shoal/spaces/list", json!({})).await;

    answered.sort_unstable();
    assert_eq!(answered, [subscribe, first, second, third]);
    let first_update = update_where(&mut user, &id, |_| true).await;
    assert_eq!(first_update["kind"], "snapshot");
    let changed = update_where(&mut user, &id, |update| {
        update["kind"] == "changed" && update["record"]["record"]["space"]["name"] == "second"
    })
    .await;
    let record = &changed["record"];
    assert_eq!(record["key"]["kind"], "space", "{record}");
    assert_eq!(
        record["key"]["id"], record["record"]["space"]["id"],
        "{record}"
    );
    assert!(user.response(listed).await.get("result").is_some());
}

#[tokio::test]
async fn cancelling_a_wait_answers_it_once_as_cancelled() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;
    let thread = fixture.open_request(&mut user).await;
    let params = json!({"thread": selector(&thread), "after": last_post_id(&thread)});

    let waiting = user.request("shoal/threads/await_post", params).await;
    let listed = user.result("shoal/agents/list", json!({})).await;
    user.cancel(waiting).await;
    let cancelled = user.response(waiting).await;
    user.cancel(waiting).await;
    let later = user.call("shoal/spaces/list", json!({})).await;

    assert!(listed.is_array());
    assert_eq!(error_code(&cancelled).0, codes::REQUEST_CANCELLED);
    assert!(later.get("result").is_some(), "{later}");
}

#[tokio::test]
async fn cancelling_a_queued_write_drops_it_unsent() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;
    let thread = fixture.open_request(&mut user).await;
    let selector = selector(&thread);
    let post = json!({"jsonrpc": "2.0", "id": 70, "method": "shoal/threads/post",
        "params": {"thread": selector, "text": "Never sent"}});
    let cancel = json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": 70}});
    let both = [post, cancel].map(|message| {
        let body = serde_json::to_vec(&message).unwrap();
        [
            format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes(),
            body,
        ]
        .concat()
    });

    tokio::io::AsyncWriteExt::write_all(&mut user.input, &both.concat())
        .await
        .unwrap();
    let cancelled = user.response(70).await;
    let shown = user
        .result("shoal/threads/show", json!({"thread": selector}))
        .await;

    assert_eq!(error_code(&cancelled).0, codes::REQUEST_CANCELLED);
    assert_eq!(shown["posts"].as_array().unwrap().len(), 1, "{shown:#}");
    conforms(&shown, "shoal/threads/show");
}

#[tokio::test]
async fn unsubscribing_stops_the_updates() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;
    let subscribed = user
        .result(
            "shoal/subscriptions/subscribe",
            json!({"topics": ["spaces"]}),
        )
        .await;
    let id = subscribed["subscription"].clone();
    update_where(&mut user, &id, |update| update["kind"] == "snapshot").await;

    let unsubscribed = user
        .result(
            "shoal/subscriptions/unsubscribe",
            json!({"subscription": id}),
        )
        .await;
    fixture.daemon.workspace("second").await;
    let again = user
        .call(
            "shoal/subscriptions/unsubscribe",
            json!({"subscription": id}),
        )
        .await;
    let listed = user.call("shoal/spaces/list", json!({})).await;

    assert_eq!(unsubscribed, Value::Null);
    assert_eq!(
        error_code(&again),
        (codes::SHOAL_FAILURE, Some("no_subscription"))
    );
    assert!(listed.get("result").is_some());
    assert!(user.notifications.is_empty(), "{:?}", user.notifications);
}

#[tokio::test]
async fn a_new_connection_subscribes_again_from_a_fresh_snapshot() {
    let fixture = Fixture::start().await;
    let mut first = fixture.client(fixture.user()).await;
    let subscribed = first
        .result(
            "shoal/subscriptions/subscribe",
            json!({"topics": ["spaces"]}),
        )
        .await;
    update_where(&mut first, &subscribed["subscription"], |_| true).await;
    first.disconnect().await;
    fixture.daemon.workspace("second").await;

    let mut second = fixture.client(fixture.user()).await;
    let subscribed = second
        .result(
            "shoal/subscriptions/subscribe",
            json!({"topics": ["spaces"]}),
        )
        .await;
    let snapshot = update_where(&mut second, &subscribed["subscription"], |_| true).await;

    assert_eq!(snapshot["kind"], "snapshot");
    let names: Vec<&Value> = (snapshot["records"].as_array().unwrap().iter())
        .map(|record| &record["record"]["space"]["name"])
        .collect();
    assert!(names.contains(&&json!("second")), "{names:?}");
}

#[tokio::test]
async fn disconnecting_cancels_waits_and_ends_the_session() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;
    let thread = fixture.open_request(&mut user).await;
    let params = json!({"thread": selector(&thread), "after": last_post_id(&thread)});
    let waiting = user.request("shoal/threads/await_post", params).await;
    user.result(
        "shoal/subscriptions/subscribe",
        json!({"topics": ["threads"]}),
    )
    .await;

    let sent = user.disconnect().await;

    let answered: Vec<&Value> = sent
        .iter()
        .filter(|message| message["id"] == json!(waiting))
        .collect();
    assert_eq!(answered.len(), 1, "{sent:?}");
    assert_eq!(error_code(answered[0]).0, codes::REQUEST_CANCELLED);
}

#[tokio::test]
async fn refusals_carry_their_code() {
    let fixture = Fixture::start().await;
    let second = fixture.daemon.workspace("second").await;
    let mut agent = fixture.client(fixture.agent(&second).await).await;
    let mut user = fixture.client(fixture.user()).await;

    let outside = json!({"name": "Rebase", "to": fixture.space(), "kind": "request"});
    let refused = agent.call("shoal/threads/open", outside).await;
    let missing = user
        .call("shoal/threads/show", json!({"thread": "s99/t9"}))
        .await;

    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("scope_denied")),
        "{refused}"
    );
    assert_eq!(
        error_code(&missing),
        (codes::SHOAL_FAILURE, Some("not_found")),
        "{missing}"
    );
}

#[tokio::test]
async fn the_current_space_is_the_one_the_clients_directory_is_in() {
    let fixture = Fixture::start().await;
    let worktree = fixture.workspace.repository.worktree.path.clone();
    let mut client = Client::connect_in(fixture.user(), Some(worktree));
    client.initialize().await;

    let opened = fixture.open_request(&mut client).await;

    let resolved = (client.result("shoal/spaces/resolve_current", json!({"current": "."}))).await;
    let listing = client
        .result("shoal/threads/list", json!({"space": "."}))
        .await;
    let previous = client
        .call("shoal/threads/list", json!({"space": "-"}))
        .await;

    assert_eq!(resolved["selector"], json!(fixture.space()), "{resolved}");
    let threads = listing["threads"].as_array().unwrap();
    assert!(
        threads.iter().any(|thread| thread["id"] == opened["id"]),
        "{listing}"
    );
    assert_eq!(
        error_code(&previous),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{previous}"
    );
}

#[tokio::test]
async fn a_method_without_a_space_acts_on_the_one_the_clients_directory_is_in() {
    let fixture = Fixture::start().await;
    let worktree = fixture.workspace.repository.worktree.path.clone();
    let mut client = Client::connect_in(fixture.user(), Some(worktree));
    client.initialize().await;
    let opened = fixture.open_request(&mut client).await;

    let switch = json!({"thread": opened["selector"]});
    let switched = client.result("shoal/threads/switch", switch).await;
    let current = json!({"space": fixture.space()});
    let current = client.result("shoal/threads/current", current).await;

    assert_eq!(switched["id"], opened["id"], "{switched}");
    assert_eq!(current["id"], opened["id"], "{current}");
}

#[tokio::test]
async fn a_texts_references_resolve_in_the_clients_directory() {
    let fixture = Fixture::start().await;
    let worktree = fixture.workspace.repository.worktree.path.clone();
    let mut client = Client::connect_in(fixture.user(), Some(worktree));
    client.initialize().await;

    let params = json!({
        "name": "Which space?",
        "kind": "question",
        "to": fixture.space(),
        "body": "Is this [[s.]]?",
    });
    let thread = client.result("shoal/threads/open", params).await;

    let reference = &thread["posts"][0]["references"][0];
    assert_eq!(reference["selector"], json!(fixture.space()), "{thread}");
}

#[tokio::test]
async fn an_agent_alerts_up_with_a_file_and_the_user_reads_it_once() {
    let fixture = Fixture::start().await;
    let worktree = fixture.workspace.repository.worktree.path.clone();
    std::fs::write(worktree.join("report.md"), "All green\n").unwrap();
    let local = Local {
        directory: Some(worktree),
        in_own_space: true,
        ..Local::default()
    };
    let mut agent = Client::connect_with(fixture.agent(&fixture.workspace).await, local);
    agent.initialize().await;
    let mut user = fixture.client(fixture.user()).await;

    let alert = json!({"text": "Done.", "attach": [{"path": "report.md"}]});
    let sent = agent.result("shoal/alerts/send", alert).await;
    let unread = json!({"unread": true});
    let first = user.result("shoal/alerts/list", unread.clone()).await;
    let again = user.result("shoal/alerts/list", unread).await;

    conforms(&sent, "shoal/alerts/send");
    let alerts = first.as_array().unwrap();
    let done = (alerts.iter()).find(|alert| alert["message"] == "Done.");
    let done = done.unwrap_or_else(|| panic!("no alert of the agent: {first}"));
    assert_eq!(done["files"].as_array().map(Vec::len), Some(1), "{done}");
    let read_again = (again.as_array().unwrap().iter()).any(|alert| alert["message"] == "Done.");
    assert!(!read_again, "{again}");
}

#[tokio::test]
async fn alert_listings_and_recipients_default_to_the_callers_own_space() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;
    let local = Local {
        in_own_space: true,
        ..Local::default()
    };
    let mut agent = Client::connect_with(fixture.agent(&fixture.workspace).await, local);
    agent.initialize().await;

    let to = json!({"kind": "space", "space": fixture.space()});
    user.result("shoal/alerts/send", json!({"text": "Rebase.", "to": to}))
        .await;
    let unnamed = user
        .call("shoal/alerts/send", json!({"text": "Lost."}))
        .await;
    let both = json!({"of": {"kind": "every", "space": fixture.space()}});
    let conflicting = user.call("shoal/alerts/list", both).await;
    let own = agent
        .result("shoal/alerts/list", json!({"keep_unread": true}))
        .await;
    let of = json!({"kind": "space", "space": fixture.space()});
    let worktree = fixture.workspace.repository.worktree.path.clone();
    let mut here = Client::connect_in(fixture.user(), Some(worktree));
    here.initialize().await;
    let several = json!({"kind": "spaces", "spaces": ["."]});
    let spaced = json!({"text": "Spaced.", "to": several});
    here.result("shoal/alerts/send", spaced).await;
    let named = json!({"of": of, "keep_unread": true});
    let named = user.result("shoal/alerts/list", named).await;

    assert_eq!(
        error_code(&unnamed),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{unnamed}"
    );
    assert_eq!(
        error_code(&conflicting).0,
        codes::INVALID_PARAMS,
        "{conflicting}"
    );
    let named_alerts = named.as_array().unwrap();
    let spaced = named_alerts
        .iter()
        .any(|alert| alert["message"] == "Spaced.");
    assert!(spaced, "{named}");
    for listing in [&own, &named] {
        let alerts = listing.as_array().unwrap();
        assert!(
            alerts.iter().any(|alert| alert["message"] == "Rebase."),
            "{listing}"
        );
    }
}

#[tokio::test]
async fn a_post_carries_files_from_the_clients_directory_and_choices() {
    let fixture = Fixture::start().await;
    let worktree = fixture.workspace.repository.worktree.path.clone();
    std::fs::write(worktree.join("plan.md"), "Two ways\n").unwrap();
    let mut client = Client::connect_in(fixture.user(), Some(worktree));
    client.initialize().await;
    let opened = fixture.open_request(&mut client).await;

    let post = json!({
        "thread": opened["selector"],
        "text": "Which?",
        "attach": [{"path": "plan.md"}],
        "offer": {"kind": "choices", "choices": ["Rebase", "Merge"], "recommend": "1"},
    });
    let posted = client.result("shoal/threads/post", post).await;

    conforms(&posted, "shoal/threads/post");
    let last = posted["posts"].as_array().unwrap().last().unwrap();
    assert_eq!(last["files"].as_array().map(Vec::len), Some(1), "{last}");
    assert!(last["ui"].is_object(), "{last}");
}

#[tokio::test]
async fn an_agent_reports_progress_finishes_and_sleeps_in_its_own_space() {
    let fixture = Fixture::start().await;
    let second = fixture.daemon.workspace("second").await;
    let local = Local {
        in_own_space: true,
        ..Local::default()
    };
    let mut agent = Client::connect_with(fixture.agent(&fixture.workspace).await, local);
    agent.initialize().await;
    let blocker = SpaceSelector::Number(second.number).to_string();

    let status = json!({"status": "Testing the API"});
    agent.result("shoal/progress/set_status", status).await;
    let steps = json!({"steps": [{"name": "Write", "state": "done"}, {"name": "Test", "state": "pending"}]});
    agent.result("shoal/progress/set_steps", steps).await;
    let blocked = json!({"blocker": blocker, "reason": "Needs its API"});
    agent.result("shoal/progress/add_blocker", blocked).await;
    let progress = agent.result("shoal/progress/show", json!({})).await;
    let done = agent
        .result("shoal/assignments/done", json!({"summary": "Covered"}))
        .await;
    let undone = agent.result("shoal/assignments/undo_done", json!({})).await;
    let slept = agent
        .result("shoal/sleep/set", json!({"mode": {"kind": "turn"}}))
        .await;
    let worktree = fixture.workspace.repository.worktree.path.clone();
    let mut here = Client::connect_in(fixture.user(), Some(worktree));
    here.initialize().await;
    let current = json!({"blocker": ".", "reason": "Needs this one", "space": blocker});
    here.result("shoal/progress/add_blocker", current).await;
    let blocked = here
        .result("shoal/progress/show", json!({"space": blocker}))
        .await;
    let thread = json!({"blocker": "s1/t1", "reason": "Wrong kind", "space": blocker});
    let wrong = here.call("shoal/progress/add_blocker", thread).await;

    conforms(&progress, "shoal/progress/show");
    assert_eq!(progress["status"], "Testing the API", "{progress}");
    assert_eq!(
        progress["steps"].as_array().map(Vec::len),
        Some(2),
        "{progress}"
    );
    assert_eq!(
        progress["blockers"].as_array().map(Vec::len),
        Some(1),
        "{progress}"
    );
    conforms(&done, "shoal/assignments/done");
    conforms(&undone, "shoal/assignments/undo_done");
    assert_eq!(slept["sleep"], "turn", "{slept}");
    let id = fixture.workspace.id.to_string();
    assert!(blocked["blockers"].to_string().contains(&id), "{blocked}");
    assert_eq!(
        error_code(&wrong),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{wrong}"
    );
}

#[tokio::test]
async fn an_agent_marks_its_space_ready_and_withdraws_the_mark() {
    let fixture = Fixture::start().await;
    let local = Local {
        in_own_space: true,
        ..Local::default()
    };
    let mut agent = Client::connect_with(fixture.agent(&fixture.workspace).await, local);
    agent.initialize().await;

    let ready = agent.result("shoal/assignments/ready", json!({})).await;
    let unready = agent.result("shoal/assignments/unready", json!({})).await;
    let space = json!({"kind": "one", "item": fixture.space()});
    let wrong = agent
        .call("shoal/assignments/ready", json!({"items": space}))
        .await;

    conforms(&ready, "shoal/assignments/ready");
    assert_eq!(ready.as_array().map(Vec::len), Some(1), "{ready}");
    conforms(&unready, "shoal/assignments/unready");
    assert_eq!(unready.as_array().map(Vec::len), Some(1), "{unready}");
    assert_eq!(
        error_code(&wrong),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{wrong}"
    );
}

/// A Forgejo server where each repository has the open issue 7, which an
/// edit closes, and whose `team/repo` the fixture's repository has as its
/// origin. The global config holds its forge and `settings`.
async fn issue_forge(fixture: &Fixture, settings: &str) -> Server {
    let states = Mutex::new(HashMap::<String, String>::new());
    let server = Server::start(move |request| {
        let (method, path) = request.line.split_once(' ').unwrap();
        let issue = path.strip_prefix("/api/v1/repos/");
        let body = match issue.and_then(|issue| issue.strip_suffix("/issues/7")) {
            _ if path == "/api/v1/user" => json!({"login": "shoal-user"}),
            Some(repository) => {
                let mut states = states.lock().unwrap();
                let state = states
                    .entry(repository.to_owned())
                    .or_insert("open".to_owned());
                if method == "PATCH" {
                    let edit: Value = serde_json::from_str(&request.body).unwrap();
                    if let Some(edited) = edit["state"].as_str() {
                        *state = edited.to_owned();
                    }
                }
                json!({"number": 7, "title": "Bug", "state": *state, "assignees": []})
            }
            None => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    });
    serve_forge(fixture, server, settings).await
}

/// Make `server` the Forgejo of the fixture's repository, with `settings`
/// added to its forge's config.
async fn serve_forge(fixture: &Fixture, server: Server, settings: &str) -> Server {
    let host = &server.host;
    let forge = format!(
        "[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\nagent_token = \"agent\"\n{settings}"
    );
    configure(&fixture.daemon.manager, &forge).await;
    let origin = format!("http://{host}/team/repo");
    let path = &fixture.daemon.repository.path;
    git(path, &["remote", "set-url", "origin", &origin]);
    server
}

#[tokio::test]
async fn an_issue_links_by_selector_and_another_space_shares_it_only_when_asked() {
    let fixture = Fixture::start().await;
    let second = fixture.daemon.workspace("second").await;
    let _forge = issue_forge(&fixture, "").await;
    let mut user = fixture.client(fixture.user()).await;
    let other = SpaceSelector::Number(second.number).to_string();

    let first = json!({"item": "i7", "relation": "assigned", "space": fixture.space()});
    let linked = user.result("shoal/items/link", first).await;
    let sole = json!({"item": "i7", "relation": "assigned", "space": other});
    let refused = user.call("shoal/items/link", sole).await;
    let shared = json!({"item": "i7", "relation": "assigned", "space": other, "share": true});
    user.result("shoal/items/link", shared).await;
    let items = json!({"kind": "one", "item": "i7"});
    let unlink = json!({"relation": "assigned", "items": items, "space": other});
    let unlinked = user.result("shoal/items/unlink", unlink).await;
    let unlinked_status = (user.result("shoal/spaces/status", json!({"space": other}))).await;
    let kept_status = (user.result("shoal/spaces/status", json!({"space": fixture.space()}))).await;

    conforms(&linked, "shoal/items/link");
    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("issue_worked")),
        "{refused}"
    );
    conforms(&unlinked, "shoal/items/unlink");
    let unlinked_issue = unlinked_status.to_string().contains("/issues/7");
    assert!(!unlinked_issue, "{unlinked_status}");
    assert!(
        kept_status.to_string().contains("/issues/7"),
        "{kept_status}"
    );
}

#[tokio::test]
async fn an_issue_selector_closes_the_issue_of_the_spaces_repository() {
    let fixture = Fixture::start().await;
    let _forge = issue_forge(&fixture, "").await;
    let mut user = fixture.client(fixture.user()).await;

    let close = json!({"item": "i7", "space": fixture.space()});
    let closed = user.result("shoal/items/close", close).await;
    let pipeline = json!({"item": "ci7", "space": fixture.space()});
    let refused = user.call("shoal/items/close", pipeline).await;

    conforms(&closed, "shoal/items/close");
    assert_eq!(closed["state"], "closed", "{closed}");
    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{refused}"
    );
}

#[tokio::test]
async fn a_ci_run_is_refused_as_a_blocker() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let blockers = json!({"item": "i7", "add": ["ci7"], "space": fixture.space()});
    let refused = user.call("shoal/issues/edit_blockers", blockers).await;

    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{refused}"
    );
}

#[tokio::test]
async fn an_issue_selector_with_a_repository_closes_that_repositorys_issue() {
    let fixture = Fixture::start().await;
    let _forge = issue_forge(&fixture, "").await;
    let mut user = fixture.client(fixture.user()).await;

    let close = json!({"item": "i7", "repository": "other/repo", "space": fixture.space()});
    let closed = user.result("shoal/items/close", close).await;

    let url = closed["url"].as_str().unwrap_or_default();
    assert!(url.contains("/other/repo/issues/7"), "{closed}");
}

#[tokio::test]
async fn an_agent_closes_an_issue_of_a_registered_repository_from_its_space() {
    let fixture = Fixture::start().await;
    let _forge = issue_forge(&fixture, "").await;
    let local = Local {
        in_own_space: true,
        ..Local::default()
    };
    let mut agent = Client::connect_with(fixture.agent(&fixture.workspace).await, local);
    agent.initialize().await;

    let registered = format!("r{}", fixture.daemon.repository.number.get());
    let close = json!({"item": "i7", "repository": registered});
    let closed = agent.result("shoal/items/close", close).await;

    let url = closed["url"].as_str().unwrap_or_default();
    assert!(url.contains("/team/repo/issues/7"), "{closed}");
    assert_eq!(closed["state"], "closed", "{closed}");
}

#[tokio::test]
async fn an_agents_issue_waits_for_approval_where_issues_are_proposed() {
    let fixture = Fixture::start().await;
    let proposed = "[permissions]\nissue_open = \"propose\"\n";
    let _forge = issue_forge(&fixture, proposed).await;
    let local = Local {
        in_own_space: true,
        ..Local::default()
    };
    let mut agent = Client::connect_with(fixture.agent(&fixture.workspace).await, local);
    agent.initialize().await;

    let issue = json!({"title": "Flaky test", "body": "It failed twice."});
    let asked = agent.call("shoal/issues/open", issue).await;

    assert_eq!(
        error_code(&asked),
        (codes::SHOAL_FAILURE, Some("approval_pending")),
        "{asked}"
    );
}

#[tokio::test]
async fn the_user_holds_a_space_and_an_agent_waits_for_approval_of_its_own() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;
    let local = Local {
        in_own_space: true,
        ..Local::default()
    };
    let mut agent = Client::connect_with(fixture.agent(&fixture.workspace).await, local);
    agent.initialize().await;

    let hold = json!({"name": "review", "reason": "Reading it", "space": fixture.space()});
    let held = user.result("shoal/leases/acquire_hold", hold).await;
    let listed = (user.result("shoal/leases/holds", json!({"space": fixture.space()}))).await;
    let release = json!({"name": "review", "space": fixture.space()});
    user.result("shoal/leases/release_hold", release).await;
    let left = (user.result("shoal/leases/holds", json!({"space": fixture.space()}))).await;
    let own = json!({"name": "mine", "reason": "Not done"});
    let asked = agent.call("shoal/leases/acquire_hold", own).await;

    conforms(&held, "shoal/leases/acquire_hold");
    assert_eq!(listed.as_array().map(Vec::len), Some(1), "{listed}");
    assert_eq!(left.as_array().map(Vec::len), Some(0), "{left}");
    assert_eq!(
        error_code(&asked),
        (codes::SHOAL_FAILURE, Some("approval_pending")),
        "{asked}"
    );
    assert!(
        asked["error"]["data"]["details"]["request"].is_object(),
        "{asked}"
    );
}

#[tokio::test]
async fn a_taken_permit_is_busy_and_a_taken_port_suggests_another() {
    let fixture = Fixture::start().await;
    let second = fixture.daemon.workspace("second").await;
    configure(&fixture.daemon.manager, "[resources.lock]\ncapacity = 1\n").await;
    let mut user = fixture.client(fixture.user()).await;
    let other = SpaceSelector::Number(second.number).to_string();

    let first = json!({"pool": "lock", "space": fixture.space()});
    let permit = user.result("shoal/leases/acquire_resource", first).await;
    let taken = json!({"pool": "lock", "space": other});
    let busy = user.call("shoal/leases/acquire_resource", taken).await;
    let web = json!({"name": "web", "space": fixture.space()});
    let reserved = user.result("shoal/leases/acquire_port", web).await;
    let port = &reserved["reservation"]["port"];
    let same = json!({"name": "web", "port": port, "on_conflict": "suggest", "space": other});
    let suggested = user.result("shoal/leases/acquire_port", same).await;

    conforms(&permit, "shoal/leases/acquire_resource");
    assert_eq!(
        error_code(&busy),
        (codes::SHOAL_FAILURE, Some("busy")),
        "{busy}"
    );
    conforms(&reserved, "shoal/leases/acquire_port");
    conforms(&suggested, "shoal/leases/acquire_port");
    assert_eq!(suggested["kind"], "suggested", "{suggested}");
    assert_eq!(
        &suggested["suggestion"]["requested_port"], port,
        "{suggested}"
    );
}

#[tokio::test]
async fn resolves_selectors_alone_and_in_sets() {
    let fixture = Fixture::start().await;
    fixture.daemon.workspace("second").await;
    let mut user = fixture.client(fixture.user()).await;
    let thread = fixture.open_request(&mut user).await;
    let selector = selector(&thread);
    let own = selector.rsplit('/').next().unwrap();

    let qualified = user
        .result("shoal/spaces/resolve", json!({"selector": selector}))
        .await;
    let relative = (user.result(
        "shoal/spaces/resolve",
        json!({"selector": own, "space": fixture.space()}),
    ))
    .await;
    let page = user
        .result(
            "shoal/spaces/resolve_set",
            json!({"selectors": ["s"], "limit": 1}),
        )
        .await;
    let filtered = user
        .result(
            "shoal/spaces/resolve_set",
            json!({"selectors": ["s:-done", "t"], "space": fixture.space()}),
        )
        .await;
    let missing = user
        .call("shoal/spaces/resolve", json!({"selector": "s99"}))
        .await;

    conforms(&qualified, "shoal/spaces/resolve");
    conforms(&page, "shoal/spaces/resolve_set");
    assert_eq!(qualified["entity"]["kind"], "thread");
    assert_eq!(relative["entity"], qualified["entity"]);
    assert_eq!(page["members"].as_array().unwrap().len(), 1);
    assert!(page["next"].is_string(), "{page:#}");
    let kinds: Vec<&Value> = (filtered["members"].as_array().unwrap().iter())
        .map(|member| &member["entity"]["kind"])
        .collect();
    assert!(
        kinds.contains(&&json!("space")) && kinds.contains(&&json!("thread")),
        "{filtered:#}"
    );
    assert_eq!(error_code(&missing).1, Some("not_found"), "{missing}");
}

#[tokio::test]
async fn input_that_ends_while_a_subscription_opens_still_ends_the_session() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;
    let subscribe = user
        .request(
            "shoal/subscriptions/subscribe",
            json!({"topics": ["spaces"]}),
        )
        .await;

    let sent = user.disconnect().await;

    let answered = (sent.iter())
        .filter(|message| message["id"] == json!(subscribe))
        .count();
    assert_eq!(answered, 1, "{sent:?}");
}

#[tokio::test]
async fn an_interrupt_for_a_turn_no_agent_runs_leaves_the_space_alone() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;
    let thread = fixture.open_request(&mut user).await;

    let unguarded = user
        .result("shoal/agents/interrupt", json!({"space": fixture.space()}))
        .await;
    // The thread's number, which a space record's agent gives as an object
    // of the fields a thread record carries at its top.
    let number = json!({
        "space_number": thread["space_number"],
        "item": thread["item"],
        "number": thread["number"],
    });
    let expected = json!({"thread": number, "turn": "1"});
    let guarded = user
        .call(
            "shoal/agents/interrupt",
            json!({"space": fixture.space(), "expected": expected}),
        )
        .await;

    conforms(&unguarded, "shoal/agents/interrupt");
    assert_eq!(unguarded["turns"], json!([]));
    assert_eq!(
        error_code(&guarded),
        (codes::SHOAL_FAILURE, Some("not_found")),
        "{guarded}"
    );
}
