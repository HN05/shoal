use crate::support;

mod agent_git;
mod branches;
mod issue_blockers;
mod resumed_openings;

use support::{
    fixture::{Base, details},
    forge::{Server, github_search, github_text_search},
    git, git_with_identity,
    outcome::{refused_json, succeeded_json},
    printed, repository_with,
};

use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Output,
};

#[derive(Clone, Copy, PartialEq)]
enum Forge {
    GitHub,
    Forgejo,
}

struct Fixture {
    // Fields drop in declaration order: the server before the base removes
    // its directory.
    _server: Option<Server>,
    base: Base,
    web: String,
}

impl std::ops::Deref for Fixture {
    type Target = Base;

    fn deref(&self) -> &Base {
        &self.base
    }
}

const AGENT_TOKEN: &str = "[machine.forges.\"{forge}\"]\ntype = \"{type}\"\n\
    user_token = \"usertoken\"\nagent_token = \"agenttoken\"\n";

impl Fixture {
    /// `config` names the forge's host as `{forge}` and its type as `{type}`;
    /// unless `config` sets the host's table, its type is pinned and the user
    /// has the token `usertoken` there, which agents' changes use too.
    fn new(forge: Forge, config: &str) -> Self {
        let root = support::fixture::home();
        let server = (forge == Forge::Forgejo).then(|| Server::start(root.path()));
        let host = server
            .as_ref()
            .map_or_else(|| "github.com".to_owned(), |server| server.host.clone());
        let kind = match forge {
            Forge::GitHub => "github",
            Forge::Forgejo => "forgejo",
        };
        let mut config = config.replace("{forge}", &host).replace("{type}", kind);
        let table = format!("[machine.forges.\"{host}\"]");
        if !config.contains(&table) {
            config.push_str(&format!(
                "\n{table}\ntype = \"{kind}\"\nuser_token = \"usertoken\"\n\
                 agent_token = {{ same_as = \"user_token\" }}\n"
            ));
        }
        let (web, origin) = match forge {
            Forge::GitHub => (
                "https://github.com/team/project".to_owned(),
                "git@github.com:team/project.git".to_owned(),
            ),
            Forge::Forgejo => (
                format!("http://{host}/team/project"),
                format!("http://{host}/team/project.git"),
            ),
        };
        let fixture = Self {
            _server: server,
            base: Base::start(root, &config, "repo", &[("tracked", "committed\n")]),
            web,
        };
        let repo = fixture.repo.to_str().unwrap();
        fixture.started(&[repo, "--branch", "topic"]);
        git(&fixture.repo, &["remote", "add", "origin", &origin]);
        git(
            &fixture.repo,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        );
        fixture
    }

    fn write_config(&self, config: &str) {
        fs::write(self.root.path().join(".config/shoal/config.toml"), config).unwrap();
    }

    fn respond(&self, responses: Value) {
        support::forge::respond(self.root.path(), &responses);
    }

    /// Run the link command `args` while the forge shows every discussion
    /// and review empty, then answer as before, so the link's watch starts
    /// before what the answers hold and reports it.
    fn link_before_discussion(&self, args: &[&str]) -> Value {
        let file = self.root.path().join("forge/responses.json");
        let responses: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        let mut quiet = responses.clone();
        for (key, answer) in quiet.as_object_mut().unwrap() {
            if key.starts_with("GET ") && (key.contains("/comments?") || key.contains("/reviews?"))
            {
                *answer = json!({"body": []});
            }
        }
        self.respond(quiet);
        let linked = self.ok(args);
        let space = (args.iter().position(|arg| *arg == "--space")).map(|at| args[at + 1]);
        if let Some(space) = space.filter(|_| args.contains(&"assigned")) {
            self.take_assignment(space);
        }
        self.respond(responses);
        linked
    }

    /// Requests since the last call, as `[key, body, auth]`.
    fn requests(&self) -> Vec<Value> {
        let log = self.root.path().join("forge/requests.jsonl");
        let text = fs::read_to_string(&log).unwrap_or_default();
        let _ = fs::remove_file(&log);
        text.lines()
            .map(|line| {
                let request: Value = serde_json::from_str(line).unwrap();
                json!([request["key"], request["body"], request["auth"]])
            })
            .collect()
    }

    fn ok_in_topic(&self, args: &[&str]) -> Value {
        self.ok_from(self.command().current_dir(self.topic()), args)
    }

    fn run_in_topic(&self, args: &[&str]) -> Output {
        self.output(self.command().current_dir(self.topic()).args(args))
    }

    fn topic(&self) -> PathBuf {
        let status = self.space(&self.id("topic"));
        PathBuf::from(status["path"].as_str().unwrap())
    }

    fn events(&self) -> Vec<Value> {
        let output = self.run(&["--json", "internal", "events"]);
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

/// GitHub's discussion of the PR at `endpoint`: a review whose comment 5
/// has the reply 6, which number as posts 2 and 3.
fn review_discussion(endpoint: &str) -> Value {
    let issue = endpoint.replace("/pulls/", "/issues/");
    let review_comment = |id: u64| {
        json!({"id": id, "pull_request_review_id": 11, "user": {"login": "bot"},
            "path": "a.rs", "line": 3, "body": "Why?", "created_at": "t2"})
    };
    json!({
        format!("GET {endpoint}"): {"body": pull(8, "open", "Fix", &[])},
        format!("GET {issue}"): {"body": {"number": 8, "title": "Fix", "state": "open",
            "labels": [], "pull_request": {}}},
        format!("GET {issue}/comments?per_page=100&page=1"): {"body": []},
        format!("GET {endpoint}/reviews?per_page=100&page=1"): {"body": [{"id": 11,
            "state": "COMMENTED", "user": {"login": "bot"}, "body": "", "submitted_at": "t2"}]},
        format!("GET {endpoint}/comments?per_page=100&page=1"):
            {"body": [review_comment(5), review_comment(6)]},
    })
}

fn pull(number: u64, state: &str, title: &str, labels: &[&str]) -> Value {
    json!({"number": number, "title": title, "state": state, "draft": false,
        "merged": state == "merged", "node_id": "PR_node",
        "labels": labels.iter().map(|name| json!({"name": name})).collect::<Vec<_>>(),
        "head": {"sha": "head", "ref": "topic", "repo": {"full_name": "team/project"}},
        "base": {"ref": "main"}})
}

#[test]
fn item_actions_send_rest_requests_and_record_events() {
    for forge in [Forge::GitHub, Forge::Forgejo] {
        let fixture = Fixture::new(forge, "");
        let endpoint = "repos/team/project/pulls/8";
        fixture.respond(json!({
            format!("GET {endpoint}"): [
                {"body": pull(8, "open", "Fix", &["bug"])},
                {"body": pull(8, "open", "Fix", &["bug", "ready"])},
            ],
            "PUT repos/team/project/issues/8/labels": {"body": []},
        }));
        let action = json!({"item_action": {"space": {"space": fixture.id("topic")}, "kind": "pr", "item": "8",
            "action": {"action": "edit", "add_labels": ["ready"]}}});
        let response = fixture.request(action);
        assert_eq!(response["type"], "item", "{response}");
        let url = format!(
            "{}/{}/8",
            fixture.web,
            if forge == Forge::GitHub {
                "pull"
            } else {
                "pulls"
            }
        );
        assert_eq!(
            response["data"],
            json!({"kind": "pr", "number": 8, "url": url, "title": "Fix", "state": "open",
                "labels": ["bug", "ready"], "assignees": [], "milestone": null,
                "pr": {"head": "topic", "base": "main", "draft": false, "head_commit": "head"}})
        );
        let auth = match forge {
            Forge::GitHub => json!("Bearer usertoken"),
            Forge::Forgejo => json!("token usertoken"),
        };
        assert_eq!(
            fixture.requests(),
            [
                json!([format!("GET {endpoint}"), null, auth]),
                json!(["PUT repos/team/project/issues/8/labels", {"labels": ["bug", "ready"]}, auth]),
                json!([format!("GET {endpoint}"), null, auth]),
            ]
        );
        let event = fixture
            .events()
            .into_iter()
            .find(|event| event["kind"] == "item_changed")
            .unwrap();
        assert_eq!(
            event["item"],
            json!({"kind": "pr", "url": url, "action": "edit"})
        );

        fixture.respond(json!({
            format!("GET {endpoint}"): {"body": pull(8, "open", "Fix", &[])},
            "POST repos/team/project/issues/8/comments": {"status": 403, "body": {"message": "no write access"}},
        }));
        let refused = fixture.request(
            json!({"item_action": {"space": {"space": fixture.id("topic")}, "kind": "pr",
            "item": "8", "action": {"action": "comment", "body": "hi"}}}),
        );
        assert_eq!(refused["type"], "error");
        assert!(
            refused["data"]["message"]
                .as_str()
                .unwrap()
                .contains("no write access"),
            "{refused}"
        );
    }
}

#[test]
fn an_added_exclusive_label_replaces_the_one_of_its_scope() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let endpoint = "GET repos/team/project/pulls/8";
    let labels = "GET repos/team/project/labels?limit=50&page=1";
    let put = "PUT repos/team/project/issues/8/labels";
    let edit = |add: &str| {
        fixture.request(
            json!({"item_action": {"space": {"space": fixture.id("topic")}, "kind": "pr", "item": "8",
            "action": {"action": "edit", "add_labels": [add]}}}),
        )
    };
    fixture.respond(json!({
        endpoint: [
            {"body": pull(8, "open", "Fix", &["bug", "complexity/small"])},
            {"body": pull(8, "open", "Fix", &["bug", "complexity/medium"])},
        ],
        labels: {"body": [
            {"name": "bug"},
            {"name": "complexity/small", "exclusive": true},
            {"name": "complexity/medium", "exclusive": true},
        ]},
        put: {"body": []},
    }));
    let response = edit("complexity/medium");
    assert_eq!(response["type"], "item", "{response}");
    let keys: Vec<_> = fixture
        .requests()
        .into_iter()
        .map(|request| (request[0].clone(), request[1].clone()))
        .collect();
    assert!(keys.iter().any(|(key, _)| key == labels), "{keys:?}");
    assert!(
        keys.contains(&(json!(put), json!({"labels": ["bug", "complexity/medium"]}))),
        "{keys:?}"
    );

    fixture.respond(json!({
        endpoint: {"body": pull(8, "open", "Fix", &["bug"])},
        labels: {"body": [{"name": "bug"}]},
        put: {"body": []},
    }));
    let response = edit("missing");
    assert_eq!(response["type"], "error", "{response}");
    assert!(
        response.to_string().contains("has no label missing"),
        "{response}"
    );
    let keys: Vec<_> = fixture
        .requests()
        .into_iter()
        .map(|request| request[0].clone())
        .collect();
    let put_at = keys.iter().position(|key| key == put).unwrap();
    assert!(keys[..put_at].iter().all(|key| key != labels), "{keys:?}");
}

fn user_owned() -> Value {
    json!({"status": 405, "body": {"message": "repo is not owned by an organization"}})
}

#[test]
fn forgejo_lists_organization_labels_and_reviewers_except_the_author() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let mut pr = pull(8, "open", "Fix", &[]);
    pr["user"] = json!({"login": "sam"});
    let organization = "GET orgs/team";
    let teams = "GET repos/team/project/teams";
    let mut responses = json!({
        "GET repos/team/project/labels?limit=50&page=1":
            {"body": [{"name": "bug", "color": "e11d21"}]},
        "GET orgs/team/labels?limit=50&page=1":
            {"body": [{"name": "priority/high", "color": "0052CC", "exclusive": true}]},
        organization: {"body": {"username": "team"}},
        teams: {"body": [{"name": "core"}]},
        "GET repos/team/project/reviewers": {"body": [
            {"login": "kim", "full_name": "Kim Lee"},
            {"login": "sam", "full_name": ""},
        ]},
        "GET repos/team/project/pulls/8": {"body": pr},
    });
    fixture.respond(responses.clone());
    let labels = fixture.ok_in_topic(&["label", "ls"]);
    assert_eq!(
        labels,
        json!([
            {"name": "bug", "description": "", "color": "#e11d21", "exclusive": false,
                "source": "repository"},
            {"name": "priority/high", "description": "", "color": "#0052cc", "exclusive": true,
                "source": "inherited"},
        ])
    );
    let reviewers = fixture.ok(&["pr", "reviewers", "8", "--space", &fixture.id("topic")]);
    assert_eq!(
        reviewers,
        json!([
            {"name": "kim", "display_name": "Kim Lee", "team": false},
            {"name": "team/core", "display_name": "", "team": true},
        ])
    );

    // Without a login, Forgejo shows no organization for a user, and refuses
    // the repository's teams.
    responses[organization] = json!({"status": 404, "body": {"message": "GetOrgByName"}});
    responses[teams] = json!({"status": 401, "body": {"message": "token is required"}});
    fixture.respond(responses.clone());
    let labels = fixture.ok_in_topic(&["label", "ls"]);
    assert_eq!(labels.as_array().map(Vec::len), Some(1), "{labels}");

    // A token without the read:organization scope learns that a user owns the
    // repository from its teams, which Forgejo then refuses to list.
    responses[organization] = json!({"status": 403, "body": {"message": "token scope"}});
    responses[teams] = user_owned();
    fixture.respond(responses);
    let labels = fixture.ok_in_topic(&["label", "ls"]);
    assert_eq!(labels.as_array().map(Vec::len), Some(1), "{labels}");
    let reviewers = fixture.ok(&["pr", "reviewers", "8", "--space", &fixture.id("topic")]);
    assert_eq!(
        reviewers,
        json!([{"name": "kim", "display_name": "Kim Lee", "team": false}])
    );

    fixture.respond(json!({
        "GET repos/ann/tool/labels?limit=50&page=1": {"body": [{"name": "type/bug"}]},
        "GET orgs/ann": {"status": 404, "body": {"message": "GetOrgByName"}},
    }));
    let labels = fixture.ok_in_topic(&["label", "ls", "--repo", "ann/tool"]);
    assert_eq!(
        labels,
        json!([{"name": "type/bug", "description": "", "color": "", "exclusive": false,
            "source": "repository"}])
    );
}

#[test]
fn label_deletion_asks_for_confirmation_and_deletes_the_label_it_counted() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let delete = "DELETE repos/team/project/labels/7";
    let count = |total: &str| json!({"body": [], "headers": {"X-Total-Count": total}});
    fixture.respond(json!({
        "GET repos/team/project/labels?limit=50&page=1":
            {"body": [{"id": 7, "name": "bug", "color": "e11d21", "description": ""}]},
        "GET orgs/team": {"status": 404, "body": {"message": "GetOrgByName"}},
        "GET repos/team/project/issues?state=open&type=issues&labels=bug&limit=1": count("3"),
        "GET repos/team/project/issues?state=open&type=pulls&labels=bug&limit=1": count("1"),
        delete: {"status": 204, "body": ""},
    }));
    let deletes = || {
        let requests = fixture.requests().into_iter();
        requests.filter(|request| request[0] == delete).count()
    };

    let unconfirmed = fixture.run_in_topic(&["--json", "label", "rm", "bug"]);
    assert!(!unconfirmed.status.success(), "{}", printed(&unconfirmed));
    let error = printed(&unconfirmed).to_string();
    assert!(error.contains("Open issues  3"), "{error}");
    assert!(error.contains("pass --yes"), "{error}");
    assert_eq!(deletes(), 0);

    let deleted = fixture.ok_in_topic(&["label", "rm", "bug", "--yes"]);
    assert_eq!(deleted["outcome"], "deleted", "{deleted}");
    assert_eq!(
        deleted["plan"]["uses"],
        json!({"open_issues": 3, "open_prs": 1})
    );
    assert_eq!(deletes(), 1);
}

#[test]
fn a_workspace_process_names_a_registered_repository_by_its_number_or_name() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    fixture.respond(json!({
        "GET repos/team/project/labels?limit=50&page=1": {"body": [{"name": "type/bug"}]},
        "GET orgs/team": {"status": 404, "body": {"message": "GetOrgByName"}},
    }));
    for repo in ["1", "repo"] {
        let labels = scoped(&fixture, &["label", "ls", "--repo", repo]);
        assert_eq!(labels[0]["name"], "type/bug", "--repo {repo}: {labels}");
    }
}

#[test]
fn issues_open_from_a_named_space_in_the_repository_a_number_names() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    fixture.respond(json!({
        "POST repos/team/project/issues": {"status": 201, "body": {"number": 40}},
        "GET repos/team/project/issues/40": {"body": {"number": 40, "title": "Flaky",
            "state": "open", "labels": []}},
    }));
    let topic = fixture.id("topic");
    let opened = fixture.ok(&[
        "issue", "open", "--space", &topic, "--repo", "1", "--title", "Flaky",
    ]);
    assert_eq!(opened["url"], format!("{}/issues/40", fixture.web));
}

#[test]
fn github_lists_assignable_users_and_an_organizations_teams_as_reviewers() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let mut pr = pull(8, "open", "Fix", &[]);
    pr["user"] = json!({"login": "sam"});
    fixture.respond(json!({
        "GET repos/team/project": {"body": {"owner": {"login": "team", "type": "Organization"}}},
        "GET repos/team/project/assignees?per_page=100&page=1":
            {"body": [{"login": "kim"}, {"login": "sam"}]},
        "GET repos/team/project/teams?per_page=100&page=1":
            {"body": [{"slug": "core", "name": "Core"}]},
        "GET repos/team/project/pulls/8": {"body": pr},
    }));
    let reviewers = fixture.ok(&["pr", "reviewers", "8", "--space", &fixture.id("topic")]);
    assert_eq!(
        reviewers,
        json!([
            {"name": "kim", "display_name": "", "team": false},
            {"name": "team/core", "display_name": "Core", "team": true},
        ])
    );
}

#[test]
fn apps_read_forge_items_through_the_daemon() {
    use shoal_client::forge::items::link::{ItemKind, LinkKind, Selection};
    use shoal_client::{
        connection::Connector,
        forge_reads,
        output::view::{Details, EntityView},
        views,
    };
    use shoal_protocol::{paths::Paths, protocol::ItemContext};
    fn item(shown: &[EntityView]) -> &shoal_client::forge::activity::view::ItemView {
        match shown {
            [
                EntityView {
                    details: Some(Details::Item(item)),
                    ..
                },
            ] => &item.view,
            _ => panic!("expected one item view"),
        }
    }
    let fixture = Fixture::new(Forge::Forgejo, AGENT_TOKEN);
    let mut responses = failed_check_responses();
    let mut pr = pull(8, "open", "Fix", &[]);
    pr["head"]["sha"] = json!("head");
    pr["user"] = json!({"login": "sam"});
    for (key, body) in [
        ("GET repos/team/project/pulls/8", pr),
        (
            "GET repos/team/project/compare/head...main?files=false&stat=false&verification=false",
            json!({"total_commits": 0}),
        ),
        (
            "GET repos/team/project/issues/8/timeline?limit=50&page=1",
            json!([]),
        ),
        (
            "GET repos/team/project/pulls/8/reviews?limit=50&page=1",
            json!([]),
        ),
        (
            "GET repos/team/project/commits/head/status?limit=50",
            json!({"total_count": 1, "statuses": [{"context": "rust", "status": "failure"}]}),
        ),
        (
            "GET repos/team/project/actions/runs?limit=50&page=1&head_sha=head",
            json!({"workflow_runs": []}),
        ),
        (
            "GET repos/team/project/labels?limit=50&page=1",
            json!([{"name": "bug"}]),
        ),
        ("GET orgs/team", json!({"username": "team"})),
        ("GET orgs/team/labels?limit=50&page=1", json!([])),
        ("GET repos/team/project/teams", json!([])),
        (
            "GET repos/team/project/issues/8",
            json!({"number": 8, "pull_request": {}}),
        ),
        (
            "GET repos/team/project/reviewers",
            json!([{"login": "kim", "full_name": "Kim Lee"}]),
        ),
        (
            "GET repos/team/project/issues/3",
            json!({"number": 3, "title": "Crash", "body": "Steps", "state": "open",
                "labels": [], "user": {"login": "sam"}}),
        ),
        ("GET version", json!({"version": "11.0.0+gitea-1.22.0"})),
        (
            "GET settings/ui",
            json!({"allowed_reactions": ["+1", "heart"]}),
        ),
    ] {
        responses[key] = json!({"body": body});
    }
    fixture.respond(responses.clone());
    let state = fixture.root.path().join("state");
    let app = Connector {
        paths: Paths {
            home: fixture.root.path().into(),
            config_home: fixture.root.path().join(".config"),
            socket: state.join("daemon.sock"),
            state,
        },
        scope: None,
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let topic = fixture.id("topic");
    let workspace = || ItemContext::space(topic.parse().unwrap());
    let repository = fixture.ok(&["repo", "ls"])[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let checkout = || ItemContext::Checkout(repository.clone().into());
    let pr_8 = || Selection {
        kind: Some(LinkKind::Pr),
        input: Some("8".parse().unwrap()),
    };

    for context in [workspace(), checkout()] {
        let labels = runtime
            .block_on(forge_reads::labels(&app, context.clone().into()))
            .unwrap();
        assert_eq!(
            labels.iter().map(|label| &label.name).collect::<Vec<_>>(),
            ["bug"]
        );
        let reviewers = runtime
            .block_on(
                forge_reads::reviewers(context.clone().into(), Some("8".parse().unwrap()))
                    .send(&app),
            )
            .unwrap();
        assert_eq!(
            reviewers
                .iter()
                .map(|reviewer| &reviewer.name)
                .collect::<Vec<_>>(),
            ["kim"]
        );
        let reads: Vec<Value> = fixture
            .requests()
            .into_iter()
            .map(|request| request[2].clone())
            .collect();
        assert!(
            reads.iter().all(|auth| auth == "token usertoken"),
            "{reads:?}"
        );

        let shown = runtime
            .block_on(views::read(&app, context.into(), pr_8(), false))
            .unwrap();
        let view = item(&shown);
        let details = view.details.as_ref().expect("the PR's details");
        assert_eq!((details.number, details.title.as_str()), (8, "Fix"));
        assert_eq!(
            view.check_logs
                .iter()
                .map(|log| log.failure.step.as_deref())
                .collect::<Vec<_>>(),
            [Some("Main Test")],
            "{:?}",
            view.errors
        );
        fixture.requests();
    }

    let bare_8 = || Selection {
        kind: None,
        input: Some("8".parse().unwrap()),
    };
    let shown = runtime
        .block_on(views::read(&app, workspace().into(), bare_8(), false))
        .unwrap();
    let view = item(&shown);
    assert!(view.kind == ItemKind::Pr && view.details.is_some());
    fixture.requests();

    runtime
        .block_on(forge_reads::capabilities(&app, workspace().into()))
        .unwrap();
    let reactions = runtime
        .block_on(forge_reads::reactions(&app, checkout().into()))
        .unwrap();
    assert_eq!(reactions.names, ["+1", "heart"]);
    let kind = runtime
        .block_on(forge_reads::number_kind(checkout().into(), 8).send(&app))
        .unwrap();
    assert_eq!(kind, LinkKind::Pr);
    let selected = runtime
        .block_on(forge_reads::select_items(
            &app,
            checkout().into(),
            bare_8(),
            false,
        ))
        .unwrap();
    assert_eq!(selected.items.len(), 1);
    assert_eq!(selected.items[0].kind(), LinkKind::Pr);
    let issue = runtime
        .block_on(forge_reads::issue_details(
            &app,
            workspace(),
            "3".parse().unwrap(),
        ))
        .unwrap();
    assert_eq!(
        (
            issue.number.get(),
            issue.title.as_str(),
            issue.details.as_str()
        ),
        (3, "Crash", "Steps")
    );
    let pull = runtime
        .block_on(forge_reads::pull_request(
            &app,
            checkout(),
            "8".parse().unwrap(),
        ))
        .unwrap();
    assert_eq!((pull.number.get(), pull.head.as_str()), (8, "topic"));
    let reads = fixture.requests();
    assert!(
        reads.iter().all(|request| request[2] == "token usertoken"),
        "{reads:?}"
    );

    let scope = fixture.ok(&["internal", "env", &fixture.id("topic")])["SHOAL_SCOPE_TOKEN"]
        .as_str()
        .unwrap()
        .to_owned();
    let agent = app.clone().scope(scope.into());
    let labels = runtime
        .block_on(forge_reads::labels(&agent, workspace().into()))
        .unwrap();
    assert_eq!(labels.len(), 1);
    let issue = runtime
        .block_on(forge_reads::issue_details(
            &agent,
            workspace(),
            "3".parse().unwrap(),
        ))
        .unwrap();
    assert_eq!(issue.number.get(), 3);
    let reads = fixture.requests();
    assert!(
        reads.iter().all(|request| request[2] == "token agenttoken"),
        "{reads:?}"
    );
    let refused = runtime.block_on(forge_reads::labels(&agent, checkout().into()));
    assert!(refused.is_err());

    let script = fixture.root.path().join("agent-token");
    support::install_test_script(
        &script,
        "#!/bin/sh\necho run >> \"$(dirname \"$0\")/token-runs\"\necho agenttoken\n",
    );
    let config = fs::read_to_string(fixture.root.path().join(".config/shoal/config.toml")).unwrap();
    let command = format!("agent_token = {{ cmd = [{:?}] }}", script.to_str().unwrap());
    fixture.write_config(&config.replace("agent_token = \"agenttoken\"", &command));
    fixture.ok(&["config", "reload"]);
    let target = "/team/project/actions/runs/2765/jobs/1";
    responses["GET repos/team/project/commits/head/status?limit=50"]["body"] = json!({
        "total_count": 2, "statuses": [
            {"context": "rust", "status": "failure"},
            {"context": "lint", "status": "failure"},
        ]
    });
    responses["GET repos/team/project/commits/head/statuses?limit=50&page=1"]["body"] = json!([
        {"context": "rust", "status": "failure", "target_url": target},
        {"context": "lint", "status": "failure", "target_url": target},
    ]);
    fixture.respond(responses);
    let shown = runtime
        .block_on(views::read(&agent, workspace().into(), pr_8(), false))
        .unwrap();
    let view = item(&shown);
    assert_eq!(view.check_logs.len(), 2, "{:?}", view.errors);
    let runs = fs::read_to_string(fixture.root.path().join("token-runs")).unwrap();
    assert_eq!(runs.lines().count(), 1, "{runs}");

    fs::remove_file(fixture.root.path().join("token-runs")).unwrap();
    let command = format!("user_token = {{ cmd = [{:?}] }}", script.to_str().unwrap());
    let user_only = config.replace(
        "user_token = \"usertoken\"\nagent_token = \"agenttoken\"",
        &command,
    );
    assert_ne!(user_only, config);
    fixture.write_config(&user_only);
    fixture.ok(&["config", "reload"]);
    let shown = runtime
        .block_on(views::read(&app, workspace().into(), pr_8(), false))
        .unwrap();
    let view = item(&shown);
    assert_eq!(view.check_logs.len(), 2, "{:?}", view.errors);
    let runs = fs::read_to_string(fixture.root.path().join("token-runs")).unwrap();
    assert_eq!(runs.lines().count(), 1, "{runs}");
}

fn label_pr(fixture: &Fixture) -> Value {
    fixture.request(
        json!({"item_action": {"space": {"space": fixture.id("topic")}, "kind": "pr", "item": "8",
        "action": {"action": "edit", "add_labels": ["ready"]}}}),
    )
}

#[test]
fn unknown_hosts_are_asked_once_which_forge_they_serve() {
    let config = "[machine.forges.\"ghe.invalid\"]\nuser_token = \"enterprise\"\n\
                  agent_token = { same_as = \"user_token\" }\n";
    let fixture = Fixture::new(Forge::GitHub, config);
    git(
        &fixture.repo,
        &[
            "remote",
            "set-url",
            "origin",
            "git@ghe.invalid:team/project.git",
        ],
    );
    let endpoint = "repos/team/project/pulls/8";
    fixture.respond(json!({
        "GET meta": {"body": {"installed_version": "3.14.0"}},
        "GET repos/team/project/labels?per_page=100&page=1": {"body": [{"name": "bug"}]},
        format!("GET {endpoint}"): {"body": pull(8, "open", "Fix", &["bug", "ready"])},
        "PUT repos/team/project/issues/8/labels": {"body": []},
    }));
    let keys = |fixture: &Fixture| -> Vec<Value> {
        fixture
            .requests()
            .into_iter()
            .map(|request| request[0].clone())
            .collect()
    };
    for _ in 0..2 {
        let labels = fixture.ok_in_topic(&["label", "ls"]);
        assert_eq!(labels[0]["name"], "bug");
    }
    let label_list = "GET repos/team/project/labels?per_page=100&page=1";
    let requests = fixture.requests();
    let (probes, reads) = requests.split_at(3);
    let mut probes: Vec<String> = probes
        .iter()
        .map(|request| format!("{} {}", request[0], request[2]))
        .collect();
    probes.sort();
    assert_eq!(
        probes,
        [
            "\"GET meta\" \"Bearer enterprise\"",
            "\"GET version\" \"Bearer enterprise\"",
            "\"GET version\" \"token enterprise\"",
        ]
    );
    assert_eq!(
        reads,
        [
            json!([label_list, null, "Bearer enterprise"]),
            json!([label_list, null, "Bearer enterprise"]),
        ]
    );
    let response = label_pr(&fixture);
    assert_eq!(response["type"], "item", "{response}");
    assert_eq!(
        response["data"]["url"],
        "https://ghe.invalid/team/project/pull/8"
    );
    let requests = fixture.requests();
    assert!(requests.iter().all(|request| request[0] != "GET meta"));
    assert_eq!(requests[0][2], "Bearer enterprise", "{requests:?}");
    let url = "https://ghe.invalid/team/project/pull/8";
    let linked = fixture.ok(&["link", url, "related", "--space", &fixture.id("topic")]);
    assert_eq!(linked["registered"], true, "{linked}");
    keys(&fixture);

    // Reading the log deletes it, so it is cleared once before each reload and
    // then only read until the request appears.
    let log = fixture.root.path().join("forge/requests.jsonl");
    let asked = || fs::read_to_string(&log).is_ok_and(|text| text.contains("GET meta"));
    keys(&fixture);
    fixture.ok(&["config", "reload"]);
    support::wait::wait_until("the host asked again", asked);
    fixture.respond(json!({}));
    keys(&fixture);
    fixture.ok(&["config", "reload"]);
    support::wait::wait_until("the host asked again", asked);
}

#[test]
fn pinned_hosts_are_not_asked_and_unrecognized_ones_name_the_setting() {
    let fixture = Fixture::new(
        Forge::GitHub,
        "[machine.forges.\"GHE.invalid\"]\ntype = \"github\"\nuser_token = \"usertoken\"\n\
         agent_token = { same_as = \"user_token\" }\n\
         [machine.forges.\"gitlab.invalid\"]\ntype = \"github\"\n",
    );
    git(
        &fixture.repo,
        &[
            "remote",
            "set-url",
            "origin",
            "git@ghe.invalid:team/project.git",
        ],
    );
    fixture.respond(json!({
        "GET repos/team/project/pulls/8": {"body": pull(8, "open", "Fix", &["bug", "ready"])},
        "PUT repos/team/project/issues/8/labels": {"body": []},
    }));
    assert_eq!(label_pr(&fixture)["type"], "item");
    assert!(
        fixture
            .requests()
            .iter()
            .all(|request| request[0] != "GET meta")
    );

    git(
        &fixture.repo,
        &[
            "remote",
            "set-url",
            "origin",
            "git@gitlab.invalid:team/project.git",
        ],
    );
    let url = "https://gitlab.invalid/team/project/issues/7";
    let linked = fixture.ok(&["link", url, "related", "--space", &fixture.id("topic")]);
    assert_eq!(linked["registered"], true, "{linked}");

    git(
        &fixture.repo,
        &[
            "remote",
            "set-url",
            "origin",
            "git@unknown.invalid:team/project.git",
        ],
    );
    let refused = label_pr(&fixture);
    assert_eq!(refused["type"], "error");
    let message = refused["data"]["message"].as_str().unwrap();
    assert!(
        message.contains("[machine.forges.\"unknown.invalid\"]"),
        "{message}"
    );
}

#[test]
fn a_chat_opens_issues_and_acts_on_its_linked_items() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let (mut agent, chat) = fixture.run_chat("planning", &[]);
    let created = json!({"number": 40, "title": "Flaky", "state": "open", "labels": []});
    fixture.respond(json!({
        "POST repos/team/project/issues": {"status": 201, "body": {"number": 40}},
        "GET repos/team/project/issues/40": {"body": created},
        "POST repos/team/project/issues/40/comments": {"body": {}},
    }));
    let in_chat = |args: &[&str]| {
        let output = fixture
            .command()
            .current_dir(&fixture.repo)
            .env("SHOAL_SPACE", &chat)
            .arg("--json")
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {}", printed(&output));
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let opened = in_chat(&["issue", "open", "--title", "Flaky", "--link"]);
    let url = format!("{}/issues/40", fixture.web);
    assert_eq!(
        (&opened["url"], &opened["linked"]),
        (&json!(url), &json!(true))
    );
    let chats = fixture.chats();
    let links = &chats[0]["links"];
    assert_eq!(links["issues"][0]["url"], json!(url), "{chats}");
    assert_eq!(links["opened"], json!([]), "{chats}");
    fixture.requests();
    in_chat(&["send", "i40", "Seen"]);
    let posted: Vec<_> = fixture
        .requests()
        .into_iter()
        .filter(|request| request[0].as_str().unwrap().starts_with("POST"))
        .map(|request| request[0].clone())
        .collect();
    assert_eq!(
        posted,
        [json!("POST repos/team/project/issues/40/comments")]
    );
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn a_chat_reading_a_workspaces_worktree_acts_as_itself_with_repo() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let (mut agent, chat) = fixture.run_chat("reader", &["--read", &fixture.id("topic")]);
    fixture.respond(json!({
        "GET repos/team/project/issues/40": {"body": {"number": 40, "title": "Flaky",
            "state": "open", "labels": []}},
        "POST repos/team/project/issues/40/comments": {"body": {}},
    }));
    let env = fixture.ok(&["internal", "env", &chat]);
    let mut command = fixture.command();
    command.current_dir(fixture.topic());
    for (name, value) in env.as_object().unwrap() {
        command.env(name, value.as_str().unwrap());
    }
    let url = format!("{}/issues/40", fixture.web);
    let output = fixture.output(command.args(["--json", "send", &url, "Seen"]));
    assert!(output.status.success(), "{}", printed(&output));
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn a_chat_marks_its_pr_ready_whatever_its_head_or_itself() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let (mut agent, _) = fixture.run_chat("planning", &[]);
    let marks = fixture.ok(&["ready", "--space", &fixture.id("planning")]);
    assert_eq!(marks[0]["url"], Value::Null, "{marks}");
    let inbox = fixture.ok(&["inbox"]);
    assert_eq!(inbox[0]["kind"], "ready", "{inbox}");
    assert_eq!(inbox[0]["space"]["name"], "planning", "{inbox}");
    let ready = fixture.ok(&["list", "--no-worktree", "--status", "ready"]);
    assert_eq!(ready.to_string().matches("planning").count(), 1, "{ready}");

    let mut pr = pull(9, "open", "Fix", &[]);
    pr["head"]["sha"] = json!("prhead");
    fixture.respond(json!({"GET repos/team/project/pulls/9": {"body": pr}}));
    fixture.ok(&[
        "link",
        "pr9",
        "assigned",
        "--space",
        &fixture.id("planning"),
    ]);
    let marks = fixture.ok(&["ready", "--space", &fixture.id("planning")]);
    let url = format!("{}/pulls/9", fixture.web);
    assert_eq!(marks.as_array().map(Vec::len), Some(1), "{marks}");
    assert_eq!(marks[0]["url"], json!(url), "{marks}");
    let chats = fixture.chats();
    let recorded = chats[0]["review"].as_array();
    assert_eq!(recorded.map(Vec::len), Some(1), "{chats}");
    assert_eq!(recorded.unwrap()[0]["url"], json!(url), "{chats}");
    fixture.ok(&[
        "ready",
        "--undo",
        "--no-draft",
        "--space",
        &fixture.id("planning"),
    ]);
    let chats = fixture.chats();
    assert_eq!(chats[0].get("review"), None, "{chats}");
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn changes_use_the_agent_account_and_merges_the_users() {
    for forge in [Forge::GitHub, Forge::Forgejo] {
        let fixture = Fixture::new(forge, AGENT_TOKEN);
        let (agent, user) = match forge {
            Forge::GitHub => (json!("Bearer agenttoken"), json!("Bearer usertoken")),
            Forge::Forgejo => (json!("token agenttoken"), json!("token usertoken")),
        };
        let endpoint = "repos/team/project/pulls/8";
        fixture.respond(json!({
            format!("GET {endpoint}"): {"body": pull(8, "open", "Fix", &[])},
            "POST repos/team/project/issues/8/comments": {"body": {}},
            format!("PUT {endpoint}/merge"): {"body": {"merged": true}},
            format!("POST {endpoint}/merge"): {"body": {}},
            format!("DELETE {endpoint}/merge"): {"body": {}},
            "POST graphql": {"body": {"data": {}}},
        }));
        let act = |action: Value| {
            fixture.request(
                json!({"item_action": {"space": {"space": fixture.id("topic")}, "kind": "pr",
                "item": "8", "action": action}}),
            )
        };
        assert_eq!(
            act(json!({"action": "comment", "body": "hi"}))["type"],
            "item"
        );
        let merged = act(json!({"action": "merge", "method": "rebase", "delete_branch": false}));
        assert_eq!(merged["type"], "pull_merge", "{merged}");
        let cancelled = act(json!({"action": "cancel_auto_merge"}));
        assert_eq!(cancelled["type"], "pull_merge", "{cancelled}");
        let auth: Vec<_> = fixture
            .requests()
            .into_iter()
            .filter(|request| !request[0].as_str().unwrap().starts_with("GET"))
            .map(|request| request[2].clone())
            .collect();
        assert_eq!(auth, [agent, user.clone(), user]);
    }
}

#[test]
fn pr_update_takes_in_the_base_on_the_forge_for_workspace_processes_too() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let endpoint = "repos/team/project/pulls/8";
    fixture.respond(json!({
        format!("GET {endpoint}"): {"body": pull(8, "open", "Fix", &[])},
        format!("POST {endpoint}/update?style=rebase"): {"body": null},
        format!("POST {endpoint}/update?style=merge"): {"body": null},
    }));
    let updated = fixture.ok(&[
        "pr",
        "update",
        "8",
        "--space",
        &fixture.id("topic"),
        "--method",
        "rebase",
    ]);
    assert_eq!(
        updated["url"],
        format!("{}/pulls/8", fixture.web),
        "{updated}"
    );
    let shoal = support::shoal_binary();
    let scoped = fixture.run(&[
        "run",
        "--workspace",
        &fixture.id("topic"),
        "--",
        shoal,
        "pr",
        "update",
        "8",
    ]);
    assert!(scoped.status.success(), "{}", printed(&scoped));
    let sent: Vec<_> = fixture
        .requests()
        .into_iter()
        .filter(|request| request[0].as_str().unwrap().starts_with("POST"))
        .map(|request| request[0].clone())
        .collect();
    assert_eq!(
        sent,
        [
            json!(format!("POST {endpoint}/update?style=rebase")),
            json!(format!("POST {endpoint}/update?style=merge")),
        ]
    );
}

#[test]
fn reviews_comment_as_the_agent_and_leave_verdicts_to_the_user() {
    let fixture = Fixture::new(Forge::Forgejo, AGENT_TOKEN);
    let mut pull = pull(8, "open", "Fix", &[]);
    pull["head"]["sha"] = json!("c0ffee");
    let diff = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n\
                @@ -1,2 +1,3 @@\n a\n+b\n c\n";
    fixture.respond(json!({
        "GET repos/team/project/pulls/8": {"body": pull},
        "GET repos/team/project/pulls/8.diff": {"body": diff},
        "POST repos/team/project/pulls/8/reviews": {"body": {"id": 5}},
    }));
    let scope = fixture.ok(&["internal", "env", &fixture.id("topic")])["SHOAL_SCOPE_TOKEN"]
        .as_str()
        .unwrap()
        .to_owned();
    let review = |verdict: &str, comments: Value| {
        json!({"item_action": {"space": {"space": fixture.id("topic")}, "kind": "pr", "item": "8",
            "action": {"action": "review", "verdict": verdict, "body": "Close",
                "comments": comments}}})
    };
    let posts = || -> Vec<Value> {
        fixture
            .requests()
            .into_iter()
            .filter(|request| request[0].as_str().unwrap().starts_with("POST"))
            .collect()
    };

    let line = json!([{"path": "src/a.rs", "line": 2, "body": "Why b?"}]);
    let commented = fixture.request_as(review("comment", line), Some(&scope));
    assert_eq!(commented["type"], "item", "{commented}");
    assert_eq!(
        posts(),
        [json!(["POST repos/team/project/pulls/8/reviews",
            {"event": "COMMENT", "body": "Close", "commit_id": "c0ffee",
                "comments": [{"path": "src/a.rs", "new_position": 2, "old_position": 0,
                    "body": "Why b?"}]},
            "token agenttoken"])]
    );

    let off = json!([{"path": "src/a.rs", "line": 2, "body": "Fine"},
        {"path": "src/a.rs", "line": 9, "body": "Why?"}]);
    let refused = fixture.request_as(review("comment", off), Some(&scope));
    let message = refused["data"]["message"].as_str().unwrap();
    assert!(message.contains("src/a.rs:9"), "{refused}");
    assert!(posts().is_empty());

    let mut bound = review(
        "comment",
        json!([{"path": "src/a.rs", "line": 2, "body": "Why b?"}]),
    );
    bound["item_action"]["action"]["commit"] = json!("0ld");
    let refused = fixture.request_as(bound, Some(&scope));
    assert_eq!(refused["type"], "error", "{refused}");
    assert!(posts().is_empty());

    let scoped = fixture.request_as(review("approve", json!([])), Some(&scope));
    assert_eq!(scoped["type"], "error", "{scoped}");
    assert!(fixture.requests().is_empty());
    let approved = fixture.request(review("approve", json!([])));
    assert_eq!(approved["type"], "item", "{approved}");
    let posted = posts();
    assert_eq!(posted[0][1]["event"], "APPROVED");
    assert_eq!(posted[0][2], "token usertoken");
}

#[test]
fn pr_review_takes_line_comments_from_arguments_and_a_file_and_watches_skip_it() {
    let fixture = Fixture::new(Forge::Forgejo, "[cleanup.auto]\nenabled=false\n");
    let pull = |state: &str| {
        let mut pull = pull(8, state, "Fix", &[]);
        pull["head"]["sha"] = json!("head");
        json!({"body": pull})
    };
    let reviews = |ids: &[u64]| {
        json!({"body": ids.iter().map(|id| json!({"id": id, "body": "", "state": "COMMENT",
            "comments_count": 2, "user": {"login": "dev"}})).collect::<Vec<_>>()})
    };
    let responses = |state: &str, reviewed: &[u64]| {
        json!({
            "GET repos/team/project/pulls/8": pull(state),
            "GET repos/team/project/issues/8/comments?limit=50&page=1":
                {"body": [{"id": 1, "body": "First"}]},
            "GET repos/team/project/pulls/8/reviews?limit=50&page=1": reviews(reviewed),
            "GET repos/team/project/commits/head/status?limit=50":
                {"body": {"total_count": 0, "statuses": []}},
            "GET repos/team/project/pulls/8.diff": {"body": "diff --git a/src/a.rs b/src/a.rs\n\
                --- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,2 +1,3 @@\n a\n+b\n c\n"},
            "POST repos/team/project/pulls/8/reviews": {"body": {"id": 5}},
            "GET repos/team/project/pulls/8/reviews/5/comments": {"body": [
                {"id": 51, "path": "src/a.rs", "position": 2, "body": "Why b?",
                    "user": {"login": "dev"}},
                {"id": 52, "path": "src/a.rs", "original_position": 1, "body": "Was a",
                    "user": {"login": "dev"}},
            ]},
        })
    };
    fixture.respond(responses("open", &[]));
    fixture.link_before_discussion(&["link", "pr8", "assigned", "--space", &fixture.id("topic")]);
    let first = fixture.ok(&["watch", "pr", "--space", &fixture.id("topic")]);
    assert_eq!(first["updates"][0]["kind"], "comment", "{first}");
    fixture.requests();

    let unjudged = fixture.run(&[
        "pr",
        "review",
        "--space",
        &fixture.id("topic"),
        "--body",
        "Hm",
    ]);
    assert!(!unjudged.status.success(), "{}", printed(&unjudged));
    let file = fixture.root.path().join("comments.json");
    fs::write(
        &file,
        r#"[{"path": "src/a.rs", "line": 1, "side": "old", "body": "Was a"}]"#,
    )
    .unwrap();
    let reviewed = fixture.ok(&[
        "pr",
        "review",
        "--space",
        &fixture.id("topic"),
        "--comment",
        "--line",
        "src/a.rs:2",
        "Why b?",
        "--comments-file",
        file.to_str().unwrap(),
    ]);
    assert_eq!(reviewed["number"], 8, "{reviewed}");
    let posted: Vec<_> = fixture
        .requests()
        .into_iter()
        .filter(|request| request[0] == "POST repos/team/project/pulls/8/reviews")
        .collect();
    assert_eq!(
        posted[0][1]["comments"],
        json!([
            {"path": "src/a.rs", "new_position": 2, "old_position": 0, "body": "Why b?"},
            {"path": "src/a.rs", "new_position": 0, "old_position": 1, "body": "Was a"},
        ])
    );

    fixture.respond(responses("closed", &[5]));
    let closed = fixture.ok(&["watch", "pr", "--space", &fixture.id("topic")]);
    let kinds: Vec<_> = closed["updates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|update| update["kind"].clone())
        .collect();
    assert_eq!(kinds, ["closed"], "{closed}");
}

#[test]
fn watches_do_not_report_a_forgejo_reviewer_request_as_a_review() {
    let fixture = Fixture::new(Forge::Forgejo, "[cleanup.auto]\nenabled=false\n");
    let responses = |state: &str, reviews: Value| {
        let mut pull = pull(8, state, "Fix", &[]);
        pull["head"]["sha"] = json!("head");
        json!({
            "GET repos/team/project/pulls/8": {"body": pull},
            "GET repos/team/project/issues/8/comments?limit=50&page=1":
                {"body": [{"id": 1, "body": "First"}]},
            "GET repos/team/project/pulls/8/reviews?limit=50&page=1": {"body": reviews},
            "GET repos/team/project/commits/head/status?limit=50":
                {"body": {"total_count": 0, "statuses": []}},
            "POST repos/team/project/pulls/8/requested_reviewers": {"status": 201, "body": []},
        })
    };
    fixture.respond(responses("open", json!([])));
    fixture.link_before_discussion(&["link", "pr8", "assigned", "--space", &fixture.id("topic")]);
    let first = fixture.ok(&["watch", "pr", "--space", &fixture.id("topic")]);
    assert_eq!(first["updates"][0]["kind"], "comment", "{first}");

    fixture.ok(&[
        "pr",
        "edit",
        "--space",
        &fixture.id("topic"),
        "--add-reviewer",
        "lead",
    ]);
    // Forgejo records the request as a review with no body or comments.
    let request = json!([{"id": 3, "body": "", "state": "REQUEST_REVIEW",
        "comments_count": 0, "user": {"login": "lead"}}]);
    fixture.respond(responses("closed", request));
    let closed = fixture.ok(&["watch", "pr", "--space", &fixture.id("topic")]);
    let kinds: Vec<_> = closed["updates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|update| update["kind"].clone())
        .collect();
    assert_eq!(kinds, ["closed"], "{closed}");
}

#[test]
fn review_threads_take_replies_and_ask_before_resolving_without_one() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let endpoint = "repos/team/project/pulls/8";
    let threads = |comments: Value| {
        json!({"data": {"repository": {"pullRequest": {"reviewThreads": {
            "pageInfo": {"hasNextPage": false, "endCursor": null},
            "nodes": [{"id": "T_1", "isResolved": false, "comments": {"nodes": comments}}]}}}}})
    };
    // Comment 5 is post 2 and comment 6, its reply, post 3.
    let discussion = |graphql: Value| {
        let mut responses = review_discussion(endpoint);
        responses["POST graphql"] = graphql;
        responses[format!("POST {endpoint}/comments/5/replies")] = json!({"body": {}});
        responses
    };
    fixture.respond(discussion(
        json!({"body": threads(json!([{"databaseId": 5}]))}),
    ));
    let space = fixture.id("topic");

    let unanswered = fixture.run(&["resolve", "pr8/post2", "--space", &space]);
    assert!(!unanswered.status.success(), "{}", printed(&unanswered));
    assert!(writes(&fixture).is_empty());

    fixture.ok_in_topic(&["send", "pr8/post2", "Fixed"]);
    fixture.ok(&["resolve", "pr8/post2", "--space", &space, "--yes"]);
    let sent = writes(&fixture);
    assert_eq!(
        sent[0],
        json!([format!("POST {endpoint}/comments/5/replies"), {"body": "Fixed"}])
    );
    let query = sent[1][1]["query"].as_str().unwrap();
    assert!(query.contains("resolveReviewThread"), "{query}");

    let replied = json!({"body": threads(json!([{"databaseId": 5}, {"databaseId": 6}]))});
    fixture.respond(discussion(replied));
    fixture.ok(&["resolve", "pr8/post3", "--space", &space]);
    fixture.requests();

    let first_page = threads(json!([{"databaseId": 5}]));
    let mut first_page_more = first_page.clone();
    first_page_more["data"]["repository"]["pullRequest"]["reviewThreads"]["nodes"][0]["comments"]
        ["pageInfo"] = json!({"hasNextPage": true, "endCursor": "c1"});
    let next_page = json!({"body": {"data": {"node": {"comments": {
        "pageInfo": {"hasNextPage": false, "endCursor": null}, "nodes": [{"databaseId": 6}]}}}}});
    // The post's lookup and its thread's each read both pages.
    let pages = [json!({"body": first_page_more}), next_page];
    fixture.respond(discussion(json!([pages.clone(), pages].concat())));
    fixture.ok(&["resolve", "pr8/post3", "--space", &space, "--yes"]);
    let sent: Vec<_> = (fixture.requests().into_iter())
        .filter(|request| request[0] == "POST graphql")
        .collect();
    assert_eq!(sent[3][1]["variables"], json!({"id": "T_1", "after": "c1"}));
    let query = sent[4][1]["query"].as_str().unwrap();
    assert!(query.contains("resolveReviewThread"), "{query}");

    let offered = fixture.run_in_topic(&["send", "pr8/post3", "Why?", "--choice", "Yes"]);
    let shown = printed(&offered).to_string();
    assert!(!offered.status.success(), "{shown}");
    assert!(shown.contains("only a Shoal thread"), "{shown}");
}

#[test]
fn forgejo_threads_take_replies_but_cannot_be_resolved() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let endpoint = "repos/team/project/pulls/8";
    fixture.respond(json!({
        format!("GET {endpoint}"): {"body": pull(8, "open", "Fix", &[])},
        format!("GET {endpoint}/reviews?limit=50&page=1"): {"body": [{"id": 3, "comments_count": 1,
            "state": "COMMENT", "body": "", "user": {"login": "bot"}, "submitted_at": "t"}]},
        format!("GET {endpoint}/reviews/3/comments"): {"body": [{"id": 5, "path": "a.rs",
            "position": 4, "original_position": 0, "body": "Nit", "user": {"login": "bot"},
            "created_at": "t", "resolver": null}]},
        format!("POST {endpoint}/reviews/3/comments"): {"body": {}},
        "GET repos/team/project/issues/8/comments": {"body": []},
        "GET repos/team/project/issues/8/timeline?limit=50&page=1": {"body": []},
        "GET repos/team/project/issues/8/timeline?limit=50&page=2": {"body": []},
    }));
    fixture.ok_in_topic(&["send", "pr8/post2", "Kept"]);
    let requests = fixture.requests();
    assert!(
        requests.contains(&json!([
            format!("POST {endpoint}/reviews/3/comments"),
            {"body": "Kept", "path": "a.rs", "new_position": 4, "extra_lines_count": 0},
            "token usertoken"
        ])),
        "{requests:?}"
    );
    let refused = fixture.run(&["resolve", "pr8/post2", "--space", &fixture.id("topic")]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    assert!(
        fixture
            .requests()
            .iter()
            .all(|request| request[0].as_str().unwrap().starts_with("GET")),
    );
}

#[test]
fn forgejo_views_keep_reviews_whose_comments_fail_and_retry_busy_lookups() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let endpoint = "repos/team/project/pulls/8";
    let review = |id: u64, body: &str| {
        json!({"id": id, "comments_count": 1, "state": "COMMENT", "body": body,
            "user": {"login": "bot"}, "submitted_at": "t"})
    };
    let comment = json!([{"id": 5, "path": "a.rs", "position": 4, "original_position": 0,
        "body": "Nit", "user": {"login": "bot"}, "resolver": null}]);
    fixture.respond(json!({
        format!("GET {endpoint}"): {"body": pull(8, "open", "Fix", &[])},
        "GET repos/team/project/issues/8/comments": {"body": []},
        "GET repos/team/project/issues/8/timeline?limit=50&page=1":
            {"body": [{"type": "pull_scheduled_merge"}]},
        "GET repos/team/project/issues/8/timeline?limit=50&page=2": {"body": []},
        format!("GET {endpoint}/reviews?limit=50&page=1"):
            {"body": [review(3, "Retried"), review(4, "Unreadable")]},
        format!("GET {endpoint}/reviews/3/comments"):
            [{"status": 503, "body": {"message": "busy"}}, {"body": comment}],
        format!("GET {endpoint}/reviews/4/comments"): {"status": 403, "body": {"message": "no"}},
    }));
    let view = &details(&fixture.ok(&["view", "pr8", "--space", &fixture.id("topic")]))[0];
    assert_eq!(view["pr"]["auto_merge"], json!({"method": null}), "{view}");
    let reviews = view["reviews"].as_array().unwrap();
    assert_eq!(reviews[0]["comments"][0]["body"], "Nit", "{view}");
    assert_eq!(reviews[1]["body"], "Unreadable", "{view}");
    let errors: Vec<&str> = view["errors"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|error| error.as_str().filter(|error| error.contains("review ")))
        .collect();
    assert_eq!(errors.len(), 1, "{view}");
    assert!(errors[0].contains("review 4"), "{view}");
}

#[test]
fn pr_views_count_the_base_commits_the_head_lacks() {
    for forge in [Forge::GitHub, Forge::Forgejo] {
        let fixture = Fixture::new(forge, "");
        let mut open = pull(8, "open", "Fix", &[]);
        open["head"]["sha"] = json!("c0ffee");
        let (compare, count) = match forge {
            Forge::GitHub => (
                "GET repos/team/project/compare/release/2...c0ffee?per_page=1",
                json!({"behind_by": 3, "ahead_by": 1}),
            ),
            Forge::Forgejo => (
                "GET repos/team/project/compare/c0ffee...release/2?files=false&stat=false&verification=false",
                json!({"total_commits": 3}),
            ),
        };
        open["base"]["ref"] = json!("release/2");
        fixture.respond(json!({
            "GET repos/team/project/pulls/8": {"body": open},
            compare: {"body": count},
            "GET repos/team/project/pulls/8/reviews?limit=50&page=1": {"body": []},
            "GET repos/team/project/issues/8/timeline?limit=50&page=1": {"body": []},
        }));
        let args = [
            "view",
            "pr8",
            "--space",
            &fixture.id("topic"),
            "--no-comments",
        ];
        let view = &details(&fixture.ok(&args))[0];
        assert_eq!(view["pr"]["behind"], 3, "{view}");

        fixture.respond(json!({
            "GET repos/team/project/pulls/8": {"body": pull(8, "closed", "Fix", &[])},
            "GET repos/team/project/issues/8/timeline?limit=50&page=1": {"body": []},
        }));
        fixture.requests();
        let view = &details(&fixture.ok(&args))[0];
        assert!(view["pr"].get("behind").is_none(), "{view}");
        let requests = fixture.requests();
        assert!(
            !requests
                .iter()
                .any(|request| request[0].as_str().unwrap().contains("compare")),
            "{requests:?}"
        );
    }

    let fixture = Fixture::new(Forge::GitHub, "");
    let remote = "git@gitlab.com:team/project.git";
    git(&fixture.repo, &["remote", "set-url", "origin", remote]);
    let request = json!({"iid": 8, "title": "Fix", "state": "opened", "description": "",
        "labels": [], "source_branch": "topic", "target_branch": "main", "draft": false,
        "sha": "abc", "author": {"username": "ann"}, "created_at": "t0",
        "source_project_id": 1, "target_project_id": 1});
    let mut counted = request.clone();
    counted["diverged_commits_count"] = json!(2);
    let endpoint = "projects/team%2Fproject/merge_requests/8";
    fixture.respond(json!({
        format!("GET {endpoint}"): {"body": request},
        format!("GET {endpoint}?include_diverged_commits_count=true"): {"body": counted},
    }));
    let args = [
        "view",
        "pr8",
        "--space",
        &fixture.id("topic"),
        "--no-comments",
    ];
    let view = &details(&fixture.ok(&args))[0];
    assert_eq!(view["pr"]["behind"], 2, "{view}");
}

#[test]
fn pr_views_list_the_reviewers() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let mut closed = pull(8, "closed", "Fix", &[]);
    closed["requested_reviewers"] = json!([{"login": "kim"}]);
    closed["requested_reviewers_teams"] = json!([{"name": "core"}]);
    fixture.respond(json!({"GET repos/team/project/pulls/8": {"body": closed}}));
    let args = [
        "view",
        "pr8",
        "--space",
        &fixture.id("topic"),
        "--no-comments",
    ];
    let view = &details(&fixture.ok(&args))[0];
    assert_eq!(
        view["pr"]["reviewers"],
        json!(["kim", "team/core"]),
        "{view}"
    );
}

#[test]
fn views_count_reactions_and_mark_the_logins_own() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let issue = "repos/team/project/issues/3";
    let reaction =
        |content: &str, login: &str| json!({"content": content, "user": {"login": login}});
    fixture.respond(json!({
        format!("GET {issue}"): {"body": {"number": 3, "title": "Crash", "state": "open",
            "labels": [], "user": {"login": "ann"}}},
        format!("GET {issue}/comments"): {"body": [{"id": 9, "body": "Same", "user": {"login": "bob"}}]},
        "GET user": {"body": {"login": "me"}},
        format!("GET {issue}/reactions?limit=50&page=1"):
            {"body": [reaction("+1", "ann"), reaction("heart", "ann"), reaction("+1", "me")]},
        format!("GET {issue}/dependencies?limit=50&page=1"): {"body": []},
        format!("GET {issue}/blocks?limit=50&page=1"): {"body": []},
        // Forgejo lists a comment's reactions at once, however many.
        "GET repos/team/project/issues/comments/9/reactions":
            {"body": vec![reaction("eyes", "ann"); 50]},
    }));
    let view = &details(&fixture.ok(&["view", "i3", "--space", &fixture.id("topic")]))[0];
    assert_eq!(
        view["reactions"],
        json!([{"content": "+1", "count": 2, "reacted": true},
            {"content": "heart", "count": 1, "reacted": false}]),
        "{view}"
    );
    assert_eq!(view["comments"][0]["id"], 9, "{view}");
    assert_eq!(
        view["comments"][0]["reactions"],
        json!([{"content": "eyes", "count": 50, "reacted": false}]),
        "{view}"
    );
    assert!(view.get("errors").is_none(), "{view}");

    fixture.write_config("");
    fixture.ok(&["config", "reload"]);
    let view = &details(&fixture.ok(&["view", "i3", "--space", &fixture.id("topic")]))[0];
    assert_eq!(view["reactions"][0]["reacted"], false, "{view}");
    assert!(view.get("errors").is_none(), "{view}");
    assert!(
        !fixture
            .requests()
            .iter()
            .any(|request| request[0] == "GET user" && request[2].is_null()),
    );
}

#[test]
fn views_read_another_repositorys_item_by_its_url() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let issue = "repos/team/tool/issues/5";
    fixture.respond(json!({
        format!("GET {issue}"): {"body": {"number": 5, "title": "Crash", "state": "open",
            "labels": [], "user": {"login": "ann"}}},
        format!("GET {issue}/comments"): {"body": [{"id": 9, "body": "Same", "user": {"login": "bob"}}]},
        "GET user": {"body": {"login": "me"}},
        format!("GET {issue}/reactions?limit=50&page=1"): {"body": []},
        "GET repos/team/tool/issues/comments/9/reactions": {"body": []},
        format!("GET {issue}/dependencies?limit=50&page=1"): {"body": []},
        format!("GET {issue}/blocks?limit=50&page=1"): {"body": []},
    }));
    let url = fixture.web.replace("team/project", "team/tool") + "/issues/5";
    let view = &details(&fixture.ok(&["view", &url, "--space", &fixture.id("topic")]))[0];
    assert_eq!(view["url"], url, "{view}");
    assert_eq!(view["title"], "Crash", "{view}");
    assert_eq!(view["comments"][0]["body"], "Same", "{view}");
    assert!(view.get("errors").is_none(), "{view}");
    assert_eq!(
        details(&scoped(&fixture, &["view", &url]))[0]["title"],
        "Crash"
    );
    let tool = fixture.web.replace("team/project", "team/tool");
    let mut outside = fixture.command();
    outside.current_dir(fixture.root.path());
    let view = &details(&fixture.ok_from(&mut outside, &["view", "--repo", &tool, "i5"]))[0];
    assert_eq!(view["url"], url, "{view}");
    let watched = fixture.run(&[
        "watch",
        &url,
        "--space",
        &fixture.id("topic"),
        "--timeout",
        "1",
    ]);
    assert!(!watched.status.success(), "{}", printed(&watched));
}

#[test]
fn changes_in_another_repository_are_the_users_alone() {
    let fixture = Fixture::new(Forge::Forgejo, AGENT_TOKEN);
    let issue = "repos/team/tool/issues/5";
    fixture.respond(json!({
        format!("GET {issue}"): {"body": {"number": 5, "title": "Crash", "state": "open",
            "labels": [], "user": {"login": "ann"}}},
        format!("POST {issue}/comments"): {"body": {"id": 9, "body": "Same",
            "user": {"login": "me"}}},
    }));
    let url = fixture.web.replace("team/project", "team/tool") + "/issues/5";
    let comment = ["send", url.as_str(), "Same"];
    let close = ["issue", "close", url.as_str()];
    let output = fixture.run(
        &[
            &["run", "--workspace", &fixture.id("topic"), "--"][..],
            &[support::shoal_binary()],
            &comment,
        ]
        .concat(),
    );
    let refused = String::from_utf8_lossy(&output.stderr);
    assert!(refused.contains("own repository"), "{}", printed(&output));
    assert!(fixture.requests().is_empty());
    let mut outside = fixture.command();
    outside.current_dir(fixture.root.path());
    let pinned = fixture.output(outside.args(close).args(["--repo", "repo"]));
    assert!(!pinned.status.success(), "{}", printed(&pinned));
    let local = repository_with(fixture.root.path(), "local", &[("tracked", "local\n")]);
    fixture.ok(&["repo", "add", local.to_str().unwrap()]);
    let mut outside = fixture.command();
    outside.current_dir(fixture.root.path());
    let pinned = fixture.output(outside.args(close).args(["--repo", "local"]));
    let refused = String::from_utf8_lossy(&pinned.stderr);
    assert!(refused.contains("no origin"), "{}", printed(&pinned));
    assert!(fixture.requests().is_empty());
    let mut outside = fixture.command();
    outside.current_dir(fixture.root.path());
    let commented = fixture.ok_from(&mut outside, &comment);
    assert_eq!(commented["url"], url, "{commented}");
    let requests = fixture.requests();
    assert!(
        requests
            .iter()
            .any(|request| request[0] == format!("POST {issue}/comments")),
        "{requests:?}"
    );
    assert!(
        requests
            .iter()
            .all(|request| request[2] == "token usertoken"),
        "{requests:?}"
    );
}

#[test]
fn github_reactions_find_inline_comments_and_remove_by_id() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let threads = json!({"data": {"repository": {"pullRequest": {"reviewThreads": {
        "pageInfo": {"hasNextPage": false, "endCursor": null},
        "nodes": [{"id": "T_1", "isResolved": false, "comments": {"nodes": [{"databaseId": 5}]}}]}}}}});
    let own =
        |id: u64, content: &str| json!({"id": id, "content": content, "user": {"login": "me"}});
    fixture.respond(json!({
        "GET repos/team/project/pulls/8": {"body": pull(8, "open", "Fix", &[])},
        "GET repos/team/project/issues/8": {"body": {"number": 8, "title": "Fix",
            "state": "open", "labels": [], "pull_request": {}}},
        "GET repos/team/project/issues/8/comments?per_page=100&page=1": {"body": [{"id": 6,
            "user": {"login": "ann"}, "created_at": "t1", "body": "Nice"}]},
        "GET repos/team/project/pulls/8/reviews?per_page=100&page=1": {"body": [{"id": 11,
            "state": "COMMENTED", "user": {"login": "bot"}, "body": "", "submitted_at": "t2"}]},
        "GET repos/team/project/pulls/8/comments?per_page=100&page=1": {"body": [{"id": 5,
            "pull_request_review_id": 11, "user": {"login": "bot"}, "path": "a.rs",
            "line": 3, "body": "Why?", "created_at": "t2"}]},
        "POST graphql": {"body": threads},
        "GET user": {"body": {"login": "me"}},
        "GET repos/team/project/pulls/comments/5/reactions?per_page=100&page=1": {"body": []},
        "POST repos/team/project/pulls/comments/5/reactions": {"status": 201, "body": own(7, "+1")},
        "GET repos/team/project/issues/comments/6/reactions?per_page=100&page=1":
            {"body": [own(3, "-1")]},
        "DELETE repos/team/project/issues/comments/6/reactions/3": {"status": 204},
        "GET repos/team/project/issues/8/reactions?per_page=100&page=1": {"body": [own(4, "heart")]},
    }));
    let space = ["--space", &fixture.id("topic")];
    let react = |args: &[&'static str]| [&["react"][..], args, &space].concat();
    let added = fixture.ok(&react(&["pr8/post3", "+1"]));
    assert_eq!(added["number"], 8, "{added}");
    fixture.ok(&react(&["pr8/post2", "-1", "--remove"]));
    fixture.ok(&react(&["pr8", "heart"]));
    let missing = fixture.run(&react(&["pr8/post99", "+1"]));
    assert!(!missing.status.success(), "{}", printed(&missing));
    assert!(!fixture.run(&react(&["i8", "+1"])).status.success());
    let writes = writes(&fixture);
    assert_eq!(
        writes,
        [
            json!(["POST repos/team/project/pulls/comments/5/reactions", {"content": "+1"}]),
            json!([
                "DELETE repos/team/project/issues/comments/6/reactions/3",
                null
            ]),
        ]
    );
    let event = fixture
        .events()
        .into_iter()
        .rfind(|event| event["kind"] == "item_changed")
        .unwrap();
    assert_eq!(event["item"]["action"], "react", "{event}");
}

#[test]
fn forge_reactions_list_what_the_instance_allows_or_githubs() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    fixture.respond(json!({"GET settings/ui": {"body": {"allowed_reactions": ["+1", "heart"]}}}));
    let reactions = fixture.ok_in_topic(&["forge", "reactions"]);
    assert_eq!(
        reactions,
        json!({"names": ["+1", "heart"], "accepts_other_names": false})
    );

    let fixture = Fixture::new(Forge::GitHub, "");
    fixture.ok_in_topic(&["forge", "reactions"]);
    assert!(fixture.requests().is_empty());
}

#[test]
fn forgejo_reactions_are_removed_by_content_and_left_when_already_as_asked() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let issue = "repos/team/project/issues/3";
    fixture.respond(json!({
        format!("GET {issue}"): {"body": {"number": 3, "title": "Crash", "state": "open",
            "labels": [], "user": {"login": "ann"}}},
        format!("GET {issue}/comments"): {"body": [{"id": 9, "body": "Same", "user": {"login": "bob"}}]},
        "GET user": {"body": {"login": "me"}},
        format!("GET {issue}/reactions?limit=50&page=1"): {"body": null},
        format!("POST {issue}/reactions"): {"status": 201, "body": {"content": "eyes"}},
        "GET repos/team/project/issues/comments/9/reactions":
            {"body": [{"content": "heart", "user": {"login": "Me"}}]},
        "DELETE repos/team/project/issues/comments/9/reactions": {"body": null},
    }));
    let space = ["--space", &fixture.id("topic")];
    let react = |args: &[&'static str]| [&["react"][..], args, &space].concat();
    fixture.ok(&react(&["i3", "eyes"]));
    fixture.ok(&react(&["i3/post2", "heart", "--remove"]));
    fixture.ok(&react(&["i3", "heart", "--remove"]));
    assert_eq!(
        writes(&fixture),
        [
            json!([format!("POST {issue}/reactions"), {"content": "eyes"}]),
            json!(["DELETE repos/team/project/issues/comments/9/reactions", {"content": "heart"}]),
        ]
    );
    let refused = fixture.run(&react(&["i3", "two words"]));
    assert!(!refused.status.success(), "{}", printed(&refused));
}

#[test]
fn comment_edits_change_only_the_logins_own_comments_and_are_not_reported_back() {
    let config = "[cleanup.auto]\nenabled=false\n[issue]\nassign=\"none\"\n";
    let fixture = Fixture::new(Forge::Forgejo, config);
    let issue = |state: &str| {
        json!({"body": {"number": 8, "title": "Issue", "state": state, "body": "",
            "labels": [], "pull_request": null, "user": {"login": "ann"}}})
    };
    let comments = |own: &str| {
        json!({"body": [{"id": 1, "body": "Crashes", "user": {"login": "ann"}},
            {"id": 2, "body": own, "user": {"login": "me"}}]})
    };
    fixture.respond(json!({
        "GET repos/team/project/issues/8": issue("open"),
        "GET repos/team/project/issues/8/comments?limit=50&page=1": comments("Fixd"),
        "GET repos/team/project/issues/8/comments": comments("Fixd"),
        "GET user": {"body": {"login": "me"}},
        "PATCH repos/team/project/issues/comments/2":
            {"body": {"id": 2, "body": "Fixed", "user": {"login": "me"}}},
    }));
    fixture.link_before_discussion(&["link", "i8", "assigned", "--space", &fixture.id("topic")]);
    fixture.ok(&["watch", "i", "--space", &fixture.id("topic")]);
    let note = fixture.root.path().join("note.md");
    fs::write(&note, "Fixed").unwrap();
    let edit = |comment: &str| {
        let body = note.to_str().unwrap();
        let post = format!("i8/post{comment}");
        let args = ["amend", &post, "--space", &fixture.id("topic")];
        fixture.run(&[&args[..], &["--body-file", body]].concat())
    };
    let edited = edit("3");
    assert!(edited.status.success(), "{}", printed(&edited));
    let others = edit("2");
    assert!(!others.status.success(), "{}", printed(&others));
    let missing = edit("99");
    assert!(!missing.status.success(), "{}", printed(&missing));
    fs::write(&note, "Fixd").unwrap();
    let unchanged = edit("3");
    assert!(unchanged.status.success(), "{}", printed(&unchanged));
    assert_eq!(
        writes(&fixture),
        [json!(["PATCH repos/team/project/issues/comments/2", {"body": "Fixed"}])]
    );
    let event = fixture
        .events()
        .into_iter()
        .rfind(|event| event["kind"] == "item_changed")
        .unwrap();
    assert_eq!(event["item"]["action"], "edit_comment", "{event}");
    fixture.respond(json!({
        "GET repos/team/project/issues/8": issue("closed"),
        "GET repos/team/project/issues/8/comments?limit=50&page=1": comments("Fixed"),
    }));
    let closed = fixture.ok(&["watch", "i", "--space", &fixture.id("topic")]);
    let kinds: Vec<_> = closed["updates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|update| update["kind"].clone())
        .collect();
    assert_eq!(kinds, ["closed"], "{closed}");
}

#[test]
fn github_comment_edits_reach_inline_comments() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let threads = json!({"data": {"repository": {"pullRequest": {"reviewThreads": {
        "pageInfo": {"hasNextPage": false, "endCursor": null},
        "nodes": [{"id": "T_1", "isResolved": false, "comments": {"nodes": [{"databaseId": 5}]}}]}}}}});
    fixture.respond(json!({
        "GET repos/team/project/pulls/8": {"body": pull(8, "open", "Fix", &[])},
        "GET repos/team/project/issues/8/comments?per_page=100&page=1": {"body": []},
        "GET repos/team/project/pulls/8/reviews?per_page=100&page=1": {"body": [{"id": 11,
            "state": "COMMENTED", "user": {"login": "me"}, "body": "", "submitted_at": "t2"}]},
        "GET repos/team/project/pulls/8/comments?per_page=100&page=1": {"body": [{"id": 5,
            "pull_request_review_id": 11, "user": {"login": "me"}, "path": "a.rs",
            "line": 3, "body": "Wy?", "created_at": "t2"}]},
        "POST graphql": {"body": threads},
        "GET user": {"body": {"login": "Me"}},
        "PATCH repos/team/project/pulls/comments/5": {"body": {"id": 5, "body": "Why?"}},
    }));
    let edited = fixture.ok(&[
        "amend",
        "pr8/post2",
        "--space",
        &fixture.id("topic"),
        "Why?",
    ]);
    assert_eq!(edited["number"], 8, "{edited}");
    let writes = writes(&fixture);
    assert_eq!(
        writes,
        [json!(["PATCH repos/team/project/pulls/comments/5", {"body": "Why?"}])]
    );
}

#[test]
fn forgejo_comment_edits_attach_files_to_the_comment() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let [note, image, _] = attachment_files(&fixture);
    let host = fixture.web.trim_end_matches("/team/project").to_owned();
    let url = format!("{host}/attachments/1");
    let comment = "repos/team/project/issues/comments/2";
    let comments = json!({"body": [{"id": 2, "body": "Fixed", "user": {"login": "me"}}]});
    fixture.respond(json!({
        "GET settings/attachment": attachment_settings(true, ".png", 1),
        "GET repos/team/project/issues/8": {"body": {"number": 8, "title": "Issue",
            "state": "open", "body": "", "labels": [], "pull_request": null,
            "user": {"login": "ann"}}},
        "GET repos/team/project/issues/8/comments": comments,
        "GET repos/team/project/issues/8/comments?limit=50&page=1": comments,
        "GET user": {"body": {"login": "me"}},
        format!("POST {comment}/assets?name=login.png"):
            {"status": 201, "body": {"browser_download_url": url}},
        format!("PATCH {comment}"): {"body": {"id": 2, "user": {"login": "me"}}},
    }));
    let edit = |body: &[&str]| {
        let space = fixture.id("topic");
        let args = ["amend", "i8/post2", "--space", &space, "--attach", &image];
        fixture.ok(&[&args[..], body].concat());
    };
    edit(&["--body-file", &note]);
    edit(&[]);
    let upload = json!([
        format!("POST {comment}/assets?name=login.png"),
        {"field": "attachment", "file": "login.png", "type": "image/png", "bytes": 3}
    ]);
    assert_eq!(
        writes(&fixture),
        [
            upload.clone(),
            json!([format!("PATCH {comment}"), {"body": format!("Before:\n\n![The error]({url})\n")}]),
            upload,
            json!([format!("PATCH {comment}"), {"body": format!("Fixed\n\n![login.png]({url})")}]),
        ]
    );
}

#[test]
fn github_comment_edits_attach_files_uploaded_to_the_repository() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let [_, image, _] = attachment_files(&fixture);
    let uploads = "POST https://uploads.github.com/user-attachments/assets";
    let url = "https://github.com/user-attachments/assets/1";
    fixture.respond(json!({
        "GET repos/team/project/issues/8": {"body": {"number": 8, "title": "Issue",
            "state": "open", "body": "", "labels": [], "user": {"login": "ann"}}},
        "GET repos/team/project/issues/8/comments?per_page=100&page=1":
            {"body": [{"id": 4, "body": "Fixed", "user": {"login": "me"}, "created_at": "t1"}]},
        "GET user": {"body": {"login": "me"}},
        "GET repos/team/project": {"body": {"id": 42}},
        format!("{uploads}?name=login.png&content_type=image%2Fpng&repository_id=42"):
            {"body": {"url": url}},
        "PATCH repos/team/project/issues/comments/4": {"body": {"id": 4}},
    }));
    let space = fixture.id("topic");
    fixture.ok(&["amend", "i8/post2", "--space", &space, "--attach", &image]);
    let writes = writes(&fixture);
    assert_eq!(
        writes,
        [
            json!([
                format!("{uploads}?name=login.png&content_type=image%2Fpng&repository_id=42"),
                {"file": "login.png", "type": "image/png", "bytes": 3}
            ]),
            json!(["PATCH repos/team/project/issues/comments/4", {"body": format!("Fixed\n\n![login.png]({url})")}]),
        ]
    );
}

fn attachment_files(fixture: &Fixture) -> [String; 3] {
    let shots = fixture.root.path().join("shots");
    fs::create_dir_all(&shots).unwrap();
    fs::write(shots.join("login.png"), "png").unwrap();
    fs::write(shots.join("demo.mp4"), "video").unwrap();
    fs::write(
        shots.join("note.md"),
        "Before:\n\n![The error](./login.png)\n",
    )
    .unwrap();
    ["note.md", "login.png", "demo.mp4"].map(|name| shots.join(name).to_str().unwrap().to_owned())
}

#[test]
fn github_comments_embed_files_uploaded_to_the_repository() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let [note, image, video] = attachment_files(&fixture);
    let uploads = "POST https://uploads.github.com/user-attachments/assets";
    fixture.respond(json!({
        "GET repos/team/project/pulls/8": {"body": pull(8, "open", "Fix", &[])},
        "GET repos/team/project": {"body": {"id": 42}},
        format!("{uploads}?name=login.png&content_type=image%2Fpng&repository_id=42"):
            {"body": {"url": "https://github.com/user-attachments/assets/1"}},
        format!("{uploads}?name=demo.mp4&content_type=video%2Fmp4&repository_id=42"):
            {"body": {"url": "https://github.com/user-attachments/assets/2"}},
        "POST repos/team/project/issues/8/comments": {"body": {"id": 1}},
    }));
    let video_arg = format!("{video}#Ignored for videos");
    fixture.ok_in_topic(&[
        "send",
        "pr8",
        "--body-file",
        &note,
        "--attach",
        &image,
        "--attach",
        &video_arg,
    ]);
    let sent: Vec<_> = fixture
        .requests()
        .into_iter()
        .filter(|request| request[0].as_str().unwrap().starts_with("POST"))
        .map(|request| request[1].clone())
        .collect();
    assert_eq!(
        sent,
        [
            json!({"file": "login.png", "type": "image/png", "bytes": 3}),
            json!({"file": "demo.mp4", "type": "video/mp4", "bytes": 5}),
            json!({"body": "Before:\n\n![The error](https://github.com/user-attachments/assets/1)\n\n\
                https://github.com/user-attachments/assets/2"}),
        ]
    );

    let text = fixture.root.path().join("notes.txt");
    fs::write(&text, "").unwrap();
    let refused = fixture.run_in_topic(&["send", "pr8", "--attach", text.to_str().unwrap()]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    assert!(fixture.requests().is_empty());

    let deleted = fixture.root.path().join("deleted");
    fs::create_dir(&deleted).unwrap();
    let output = support::isolated(fixture.root.path(), "bash")
        .args([
            "--noprofile",
            "--norc",
            "-c",
            "cd -- \"$1\" && rmdir -- \"$1\" || exit; shift; exec \"$@\"",
            "deleted-cwd-test",
        ])
        .arg(&deleted)
        .arg(support::shoal_binary())
        .args(["send", &format!("{}/pull/8", fixture.web), "Done"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
}

#[test]
fn gitlab_uploads_send_a_form_as_the_agent() {
    let config = "[machine.forges.\"gitlab.com\"]\nagent_token = \"agenttoken\"\n";
    let fixture = Fixture::new(Forge::GitHub, config);
    git(
        &fixture.repo,
        &[
            "remote",
            "set-url",
            "origin",
            "git@gitlab.com:team/project.git",
        ],
    );
    let [_, image, _] = attachment_files(&fixture);
    let project = "projects/team%2Fproject";
    fixture.respond(json!({
        format!("GET {project}/merge_requests/8"): {"body": {"iid": 8, "title": "Fix",
            "state": "opened", "description": "", "labels": [], "source_branch": "topic",
            "target_branch": "main", "draft": false, "sha": "abc",
            "source_project_id": 1, "target_project_id": 1}},
        format!("POST {project}/uploads"): {"status": 201, "body": {"url": "/uploads/1/login.png"}},
        format!("POST {project}/merge_requests/8/notes"): {"status": 201, "body": {"id": 5}},
    }));
    scoped(&fixture, &["send", "pr8", "--attach", &image]);
    let sent: Vec<_> = fixture
        .requests()
        .into_iter()
        .filter(|request| request[0].as_str().unwrap().starts_with("POST"))
        .map(|request| (request[1].clone(), request[2].clone()))
        .collect();
    assert_eq!(
        sent,
        [
            (
                json!({"field": "file", "file": "login.png", "type": "image/png", "bytes": 3}),
                json!("Bearer agenttoken")
            ),
            (
                json!({"body": "![login.png](/uploads/1/login.png)"}),
                json!("Bearer agenttoken")
            ),
        ]
    );
}

#[test]
fn forgejo_attaches_files_to_the_comment_or_item_that_shows_them() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let [note, image, video] = attachment_files(&fixture);
    let ledger = fixture.root.path().join("ledger.tsv");
    fs::write(&ledger, "a\tb\n").unwrap();
    let ledger = ledger.to_str().unwrap();
    let host = fixture.web.trim_end_matches("/team/project").to_owned();
    let url = |id: u64| format!("{host}/attachments/{id}");
    let comments = "repos/team/project/issues/comments/70";
    fixture.respond(json!({
        "GET settings/attachment": attachment_settings(true, ".png,.mp4,text/*", 1),
        "GET repos/team/project/pulls/8": {"body": pull(8, "open", "Fix", &[])},
        "POST repos/team/project/issues/8/comments": {"status": 201, "body": {"id": 70}},
        format!("POST {comments}/assets?name=login.png"):
            {"status": 201, "body": {"browser_download_url": url(1)}},
        format!("POST {comments}/assets?name=demo.mp4"):
            {"status": 201, "body": {"browser_download_url": url(2)}},
        format!("POST {comments}/assets?name=ledger.tsv"):
            {"status": 201, "body": {"browser_download_url": url(5)}},
        format!("PATCH {comments}"): {"body": {}},
        "GET repos/team/project/issues/3": {"body": {"number": 3, "title": "Bug",
            "state": "open", "labels": [], "body": "Steps"}},
        "POST repos/team/project/issues/3/assets?name=login.png":
            {"status": 201, "body": {"browser_download_url": url(3)}},
        "PATCH repos/team/project/issues/3": {"body": {}},
        "POST repos/team/project/issues": {"status": 201, "body": {"number": 40}},
        "GET repos/team/project/issues/40": {"body": {"number": 40, "title": "Flaky",
            "state": "open", "labels": [], "body": "Seen with `login.png`"}},
        "POST repos/team/project/issues/40/assets?name=login.png":
            {"status": 201, "body": {"browser_download_url": url(4)}},
        "PATCH repos/team/project/issues/40": {"body": {}},
    }));
    fixture.ok_in_topic(&[
        "send",
        "pr8",
        "--body-file",
        &note,
        "--attach",
        &image,
        "--attach",
        &video,
        "--attach",
        ledger,
    ]);
    let sent: Vec<_> = fixture
        .requests()
        .into_iter()
        .filter(|request| !request[0].as_str().unwrap().starts_with("GET"))
        .map(|request| (request[0].clone(), request[1].clone()))
        .collect();
    let upload = |name: &str, kind: &str, bytes: u64| json!({"field": "attachment", "file": name, "type": kind, "bytes": bytes});
    assert_eq!(
        sent,
        [
            (
                json!("POST repos/team/project/issues/8/comments"),
                json!({"body": "Before:\n\n`login.png`\n\n`demo.mp4`\n\n`ledger.tsv`"})
            ),
            (
                json!(format!("POST {comments}/assets?name=login.png")),
                upload("login.png", "image/png", 3)
            ),
            (
                json!(format!("POST {comments}/assets?name=demo.mp4")),
                upload("demo.mp4", "video/mp4", 5)
            ),
            (
                json!(format!("POST {comments}/assets?name=ledger.tsv")),
                upload("ledger.tsv", "text/tab-separated-values", 4)
            ),
            (
                json!(format!("PATCH {comments}")),
                json!({"body": format!(
                    "Before:\n\n![The error]({})\n\n<video src=\"{}\" controls></video>\n\n[ledger.tsv]({})",
                    url(1),
                    url(2),
                    url(5)
                )})
            ),
        ]
    );

    let alt = format!("{image}#Login screen");
    fixture.ok(&[
        "issue",
        "edit",
        "3",
        "--space",
        &fixture.id("topic"),
        "--attach",
        &alt,
    ]);
    let sent: Vec<_> = fixture
        .requests()
        .into_iter()
        .filter(|request| !request[0].as_str().unwrap().starts_with("GET"))
        .map(|request| request[1].clone())
        .collect();
    assert_eq!(
        sent,
        [
            upload("login.png", "image/png", 3),
            json!({"body": format!("Steps\n\n![Login screen]({})", url(3))}),
        ]
    );

    let body = format!("Seen with ![]({image})");
    let opened = fixture.ok(&[
        "issue",
        "open",
        "--space",
        &fixture.id("topic"),
        "--title",
        "Flaky",
        "--body",
        &body,
        "--attach",
        &image,
    ]);
    assert_eq!(opened["created"], true);
    let sent: Vec<_> = fixture
        .requests()
        .into_iter()
        .filter(|request| !request[0].as_str().unwrap().starts_with("GET"))
        .map(|request| request[1].clone())
        .collect();
    assert_eq!(
        sent,
        [
            json!({"title": "Flaky", "body": "Seen with `login.png`"}),
            upload("login.png", "image/png", 3),
            json!({"body": format!("Seen with ![login.png]({})", url(4))}),
        ]
    );
}

#[test]
fn forgejo_sends_a_comments_files_again_while_the_forge_is_busy() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let [_, image, _] = attachment_files(&fixture);
    let comments = "repos/team/project/issues/comments/70";
    let busy = json!({"status": 503, "body": {"message": "busy"}});
    fixture.respond(json!({
        "GET settings/attachment": attachment_settings(true, "", 1),
        "GET repos/team/project/pulls/8": {"body": pull(8, "open", "Fix", &[])},
        "POST repos/team/project/issues/8/comments": {"status": 201, "body": {"id": 70}},
        format!("POST {comments}/assets?name=login.png"): [busy,
            {"status": 201, "body": {"browser_download_url": "/attachments/1"}}],
        // A proxy's 502 may follow a change the forge made, which only the
        // update is safe to repeat.
        format!("PATCH {comments}"): [{"status": 502, "body": "bad gateway"}, {"body": {}}],
    }));
    fixture.ok_in_topic(&["send", "pr8", "Seen", "--attach", &image]);
    let sent: Vec<_> = fixture
        .requests()
        .into_iter()
        .filter(|request| !request[0].as_str().unwrap().starts_with("GET"))
        .map(|request| request[0].clone())
        .collect();
    let upload = json!(format!("POST {comments}/assets?name=login.png"));
    let edit = json!(format!("PATCH {comments}"));
    assert_eq!(
        sent,
        [
            json!("POST repos/team/project/issues/8/comments"),
            upload.clone(),
            upload,
            edit.clone(),
            edit,
        ]
    );
}

fn attachment_settings(enabled: bool, allowed_types: &str, max_size: u64) -> Value {
    json!({"body": {"enabled": enabled, "allowed_types": allowed_types,
        "max_size": max_size, "max_files": 5}})
}

#[test]
fn forgejo_refuses_files_its_settings_refuse_before_posting() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let [_, image, video] = attachment_files(&fixture);
    for (settings, file, refusal) in [
        (attachment_settings(false, "", 1), &image, "does not accept"),
        (attachment_settings(true, ".png", 1), &video, ".png"),
    ] {
        fixture.respond(json!({"GET settings/attachment": settings}));
        for args in [
            &["send", "pr8", "Seen"][..],
            &["issue", "open", "--title", "Flaky"],
        ] {
            let refused = fixture.run_in_topic(&[args, &["--attach", file]].concat());
            assert!(
                String::from_utf8_lossy(&refused.stderr).contains(refusal),
                "{}",
                printed(&refused)
            );
            let sent: Vec<_> = fixture
                .requests()
                .into_iter()
                .map(|request| request[0].clone())
                .collect();
            assert_eq!(sent, [json!("GET settings/attachment")]);
        }
    }
}

#[test]
fn watches_read_every_page_of_a_discussion() {
    let fixture = Fixture::new(Forge::Forgejo, "[cleanup.auto]\nenabled=false\n");
    let issue = json!({"body": {"number": 8, "title": "Issue", "state": "open", "body": "",
        "labels": [], "pull_request": null}});
    let page = |ids: std::ops::RangeInclusive<u64>, last: &str| {
        json!({"body": ids.map(|id| json!({"id": id, "body": if id == 51 { last } else { "old" }}))
            .collect::<Vec<_>>()})
    };
    let respond = |last: &str| {
        fixture.respond(json!({
            "GET repos/team/project/issues/8": issue,
            "GET repos/team/project/issues/8/comments?limit=50&page=1": page(1..=50, last),
            "GET repos/team/project/issues/8/comments?limit=50&page=2": page(51..=51, last),
        }))
    };
    respond("first");
    fixture.link_before_discussion(&["link", "i8", "assigned", "--space", &fixture.id("topic")]);
    let first = fixture.ok(&["watch", "i", "--space", &fixture.id("topic")]);
    assert_eq!(first["updates"][0]["kind"], "comment", "{first}");
    respond("edited");
    let edited = fixture.ok(&[
        "watch",
        "i",
        "--space",
        &fixture.id("topic"),
        "--timeout",
        "600",
    ]);
    assert_eq!(edited["updates"][0]["kind"], "comment", "{edited}");
}

#[test]
fn watches_deliver_item_activity_while_git_fails_in_the_worktree() {
    let fixture = Fixture::new(Forge::Forgejo, "[cleanup.auto]\nenabled=false\n");
    fixture.respond(json!({
        "GET repos/team/project/issues/8": {"body": {"number": 8, "title": "Issue",
            "state": "open", "body": "", "labels": [], "pull_request": null}},
        "GET repos/team/project/issues/8/comments?limit=50&page=1":
            {"body": [{"id": 1, "body": "Hello?"}]},
    }));
    fixture.link_before_discussion(&["link", "i8", "assigned", "--space", &fixture.id("topic")]);
    let workspace = fixture.space(&fixture.id("topic")).clone();
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(path.join(".git"), "gitdir: missing\n").unwrap();
    let result = fixture.ok(&["watch", "--space", &fixture.id("topic"), "--timeout", "600"]);
    let updates = result["updates"].as_array().unwrap();
    assert!(
        updates.iter().any(|update| update["kind"] == "comment"),
        "{result}"
    );
    assert!(
        updates
            .iter()
            .any(|update| update["kind"] == "lookup_failed" && update["url"] == "topic"),
        "{result}"
    );
}

#[test]
fn watches_report_a_failed_item_lookup_without_failing() {
    let fixture = Fixture::new(Forge::Forgejo, "[cleanup.auto]\nenabled=false\n");
    let issue = json!({"body": {"number": 8, "title": "Issue", "state": "open", "body": "",
        "labels": [], "pull_request": null}});
    let comments = "GET repos/team/project/issues/8/comments?limit=50&page=1";
    fixture.respond(json!({
        "GET repos/team/project/issues/8": issue,
        comments: {"body": [{"id": 1, "body": "Hello?"}]},
    }));
    fixture.link_before_discussion(&["link", "i8", "assigned", "--space", &fixture.id("topic")]);
    let first = fixture.ok(&[
        "watch",
        "i",
        "--space",
        &fixture.id("topic"),
        "--timeout",
        "600",
    ]);
    assert_eq!(first["updates"][0]["kind"], "comment", "{first}");

    fixture.respond(json!({
        "GET repos/team/project/issues/8": {"status": 404, "body": {"message": "gone"}},
    }));
    let failed = fixture.ok(&[
        "watch",
        "i",
        "--space",
        &fixture.id("topic"),
        "--timeout",
        "600",
    ]);
    let updates = failed["updates"].as_array().unwrap();
    assert_eq!(updates.len(), 1, "{failed}");
    assert_eq!(updates[0]["kind"], "lookup_failed", "{failed}");
    let message = updates[0]["message"].as_str().unwrap();
    assert!(message.starts_with("issue lookup failed: "), "{message}");
    let named = fixture.run(&[
        "watch",
        "i8",
        "--space",
        &fixture.id("topic"),
        "--timeout",
        "600",
    ]);
    assert!(!named.status.success(), "{}", printed(&named));

    fixture.respond(json!({
        "GET repos/team/project/issues/8": issue,
        comments: {"body": [{"id": 1, "body": "Hello?"}, {"id": 2, "body": "Back"}]},
    }));
    let recovered = fixture.ok(&[
        "watch",
        "i",
        "--space",
        &fixture.id("topic"),
        "--timeout",
        "600",
    ]);
    let updates = recovered["updates"].as_array().unwrap();
    assert_eq!(updates.len(), 1, "{recovered}");
    assert_eq!(updates[0]["kind"], "comment", "{recovered}");
}

#[test]
fn watches_do_not_report_the_agents_own_comments_back() {
    let fixture = Fixture::new(Forge::Forgejo, "[cleanup.auto]\nenabled=false\n");
    let issue = |state: &str| {
        json!({"body": {"number": 8, "title": "Issue", "state": state, "body": "",
            "labels": [], "pull_request": null}})
    };
    let comments = |ids: &[u64]| {
        json!({"body": ids.iter().map(|id| json!({"id": id, "body": format!("comment {id}")}))
            .collect::<Vec<_>>()})
    };
    fixture.respond(json!({
        "GET repos/team/project/issues/8": issue("open"),
        "GET repos/team/project/issues/8/comments?limit=50&page=1": comments(&[1]),
    }));
    fixture.link_before_discussion(&["link", "i8", "assigned", "--space", &fixture.id("topic")]);
    let first = fixture.ok(&["watch", "i", "--space", &fixture.id("topic")]);
    assert_eq!(first["updates"][0]["kind"], "comment", "{first}");

    fixture.respond(json!({
        "GET repos/team/project/issues/8": issue("open"),
        "POST repos/team/project/issues/8/comments": {"body": {"id": 2, "body": "comment 2"}},
        "GET repos/team/project/issues/8/comments?limit=50&page=1": comments(&[1, 2]),
    }));
    let note = fixture.root.path().join("note.md");
    fs::write(&note, "comment 2").unwrap();
    let body = note.to_str().unwrap();
    scoped(&fixture, &["send", "i8", "--body-file", body]);
    let [_, image, _] = attachment_files(&fixture);
    fixture.respond(json!({
        "GET settings/attachment": attachment_settings(true, "", 1),
        "GET repos/team/project/issues/8": issue("open"),
        "POST repos/team/project/issues/8/comments": {"body": {"id": 3, "body": "`login.png`"}},
        "POST repos/team/project/issues/comments/3/assets?name=login.png":
            {"status": 422, "body": {"message": "refused"}},
    }));
    let failed = scoped_output(&fixture, &["send", "i8", "--attach", &image]);
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(!failed.status.success(), "{stderr}");
    fixture.respond(json!({
        "GET repos/team/project/issues/8": issue("closed"),
        "GET repos/team/project/issues/8/comments?limit=50&page=1": comments(&[1, 2, 3]),
    }));
    let closed = fixture.ok(&["watch", "i", "--space", &fixture.id("topic")]);
    let kinds: Vec<_> = closed["updates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|update| update["kind"].clone())
        .collect();
    assert_eq!(kinds, ["closed"], "{closed}");
}

fn discussion_page(forge: Forge, number: u64) -> String {
    let page = match forge {
        Forge::GitHub => "per_page=100",
        Forge::Forgejo => "limit=50",
    };
    format!("GET repos/team/project/issues/{number}/comments?{page}&page=1")
}

#[test]
fn watches_read_unchanged_items_as_not_modified() {
    for forge in [Forge::GitHub, Forge::Forgejo] {
        let fixture = Fixture::new(forge, "[cleanup.auto]\nenabled=false\n");
        let respond = |state: &str| {
            fixture.respond(json!({
                "GET repos/team/project/issues/8": {"body": {"number": 8, "title": "Issue",
                    "state": state, "body": "", "labels": [], "pull_request": null}},
                discussion_page(forge, 8): {"body": [{"id": 1, "node_id": "IC_1", "body": "first"}]},
            }))
        };
        respond("open");
        fixture.link_before_discussion(&[
            "link",
            "i8",
            "assigned",
            "--space",
            &fixture.id("topic"),
        ]);
        let first = fixture.ok(&["watch", "i", "--space", &fixture.id("topic")]);
        assert_eq!(first["updates"][0]["kind"], "comment", "{first}");
        fixture.requests();
        respond("closed");
        let closed = fixture.ok(&["watch", "i", "--space", &fixture.id("topic")]);
        assert_eq!(closed["updates"].as_array().unwrap().len(), 1, "{closed}");
        assert_eq!(closed["updates"][0]["kind"], "closed", "{closed}");
        let log = fs::read_to_string(fixture.root.path().join("forge/requests.jsonl")).unwrap();
        let discussion: Vec<Value> = log
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|request| request["key"].as_str().unwrap().contains("/comments"))
            .map(|request| request["status"].clone())
            .collect();
        assert!(!discussion.is_empty());
        assert!(discussion.iter().all(|status| status == 304), "{log}");
    }
}

#[test]
fn a_rate_limited_forge_slows_watches_instead_of_failing_lookups() {
    for forge in [Forge::GitHub, Forge::Forgejo] {
        let fixture = Fixture::new(forge, "[cleanup.auto]\nenabled=false\n");
        // GitHub refuses with 403 and says when its limit resets.
        let refusal = match forge {
            Forge::GitHub => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs();
                json!({"status": 403, "headers": {"X-RateLimit-Remaining": "0",
                    "X-RateLimit-Reset": (now + 3000).to_string()},
                    "body": {"message": "API rate limit exceeded"}})
            }
            Forge::Forgejo => json!({"status": 429, "headers": {"Retry-After": "3000"},
                "body": {"message": "slow down"}}),
        };
        fixture.respond(json!({
            "GET repos/team/project/issues/8": {"body": {"number": 8, "title": "Issue",
                "state": "open", "body": "", "labels": [], "pull_request": null}},
            discussion_page(forge, 8): refusal,
        }));
        fixture.ok(&["link", "i8", "assigned", "--space", &fixture.id("topic")]);
        fixture.take_assignment(&fixture.id("topic"));
        fixture.requests();
        let mut watch = fixture
            .command()
            .args(["--json", "watch", "i", "--space", &fixture.id("topic")])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let limited = || {
            let notifications = fixture.ok(&["alert", "list", "--unread", "--keep-unread"]);
            notifications
                .as_array()
                .unwrap()
                .iter()
                .any(|notification| notification["kind"] == "forge_limited")
        };
        support::wait::wait_until("the forge limit to be noticed", limited);
        let running = watch.try_wait().unwrap().is_none();
        watch.kill().unwrap();
        let output = watch.wait_with_output().unwrap();
        assert!(running, "{}", String::from_utf8_lossy(&output.stdout));
        let discussion = fixture
            .requests()
            .into_iter()
            .filter(|request| request[0].as_str().unwrap().contains("/comments"))
            .count();
        // The assignment's read met the limit, so the watch asks no more.
        assert_eq!(discussion, 0);
        let failures = fixture
            .events()
            .into_iter()
            .filter(|event| event.to_string().contains("lookup_failed"))
            .count();
        assert_eq!(failures, 0);
    }
}

#[test]
fn selectors_select_the_issue_or_pr_they_name() {
    let fixture = Fixture::new(Forge::Forgejo, "[cleanup.auto]\nenabled=false\n");
    let issue = json!({"number": 8, "title": "Issue", "state": "open", "body": "",
        "labels": [], "pull_request": null});
    let pr_issue = json!({"number": 9, "title": "Fix", "state": "open", "body": "",
        "labels": [], "pull_request": {"merged": false}});
    let mut pr = pull(9, "open", "Fix", &[]);
    pr["head"]["sha"] = json!(git(&fixture.topic(), &["rev-parse", "HEAD"]).trim());
    fixture.respond(json!({
        "GET repos/team/project/issues/8": {"body": issue},
        "GET repos/team/project/issues/9": {"body": pr_issue},
        "GET repos/team/project/pulls/9": {"body": pr.clone()},
    }));
    let bare = fixture.run(&["link", "8", "assigned", "--space", &fixture.id("topic")]);
    let refused = String::from_utf8_lossy(&bare.stderr);
    assert!(refused.contains("i8, pr8, ci8"), "{}", printed(&bare));
    fixture.ok(&["link", "i8", "assigned", "--space", &fixture.id("topic")]);
    fixture.ok(&["link", "pr9", "assigned", "--space", &fixture.id("topic")]);
    let links = &fixture.space(&fixture.id("topic"))["links"];
    assert_eq!(
        links["issues"][0]["url"],
        format!("{}/issues/8", fixture.web)
    );
    let fix = json!({"kind": "pr", "url": format!("{}/pulls/9", fixture.web), "title": "Fix"});
    assert_eq!(links["prs"], json!([fix]));

    let marks = fixture.ok(&["ready", "pr9", "--space", &fixture.id("topic")]);
    assert_eq!(marks[0]["kind"], "pr", "{marks}");
    let mut merged = pull(9, "merged", "Fix", &[]);
    merged["head"] = pr["head"].clone();
    fixture.respond(json!({
        "GET repos/team/project/issues/8": {"body": issue},
        "GET repos/team/project/pulls/9": {"body": merged},
    }));
    let output = fixture.run(&["ready", "--space", &fixture.id("topic"), "--json"]);
    assert!(output.status.success(), "{}", printed(&output));
    let marks: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(marks.as_array().unwrap().len(), 1, "{marks}");
    assert_eq!(marks[0]["kind"], "issue", "{marks}");
    fixture.ok(&["unlink", "i8", "assigned", "--space", &fixture.id("topic")]);
    let links = &fixture.space(&fixture.id("topic"))["links"];
    assert_eq!(links["issues"], json!([]), "{links}");
    assert_eq!(links["prs"], json!([fix]));

    fixture.ok(&["link", "pr10", "related", "--space", &fixture.id("topic")]);
    fixture.respond(json!({}));
    fixture.requests();
    fixture.ok(&["unlink", "pr10", "related", "--space", &fixture.id("topic")]);
    // The daemon's background syncs and polls may ask about other items.
    let asked: Vec<Value> = fixture
        .requests()
        .into_iter()
        .filter(|request| {
            request[0]
                .as_str()
                .is_some_and(|key| key.split(['/', '?']).any(|part| part == "10"))
        })
        .collect();
    assert!(asked.is_empty(), "{asked:?}");
    let links = &fixture.space(&fixture.id("topic"))["links"];
    assert_eq!(links["related"], json!([]), "{links}");
}

#[test]
fn a_pr_from_another_branch_of_the_worktree_is_assigned_and_watched() {
    let fixture = Fixture::new(Forge::Forgejo, "[cleanup.auto]\nenabled=false\n");
    git(&fixture.topic(), &["switch", "-c", "stacked"]);
    let mut pr = pull(8, "open", "Stacked", &[]);
    pr["head"] = json!({"ref": "stacked", "sha": "head"});
    fixture.respond(json!({
        "GET repos/team/project/pulls/8": {"body": pr},
        "GET repos/team/project/issues/8/comments?limit=50&page=1":
            {"body": [{"id": 1, "body": "First"}]},
        "GET repos/team/project/pulls/8/reviews?limit=50&page=1": {"body": []},
        "GET repos/team/project/commits/head/status?limit=50":
            {"body": {"total_count": 0, "statuses": []}},
    }));
    fixture.link_before_discussion(&["link", "pr8", "assigned", "--space", &fixture.id("topic")]);
    let links = &fixture.space(&fixture.id("topic"))["links"];
    let stacked =
        json!({"kind": "pr", "url": format!("{}/pulls/8", fixture.web), "title": "Stacked"});
    assert_eq!(links["prs"], json!([stacked]));
    let watched = fixture.ok(&["watch", "pr", "--space", &fixture.id("topic")]);
    assert_eq!(watched["updates"][0]["kind"], "comment", "{watched}");

    fixture.ok(&["link", "pr10", "related", "--space", &fixture.id("topic")]);
    let refused = fixture.run(&["link", "pr8", "opened", "--space", &fixture.id("topic")]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let output = fixture.run(&[
        "view",
        "--space",
        &fixture.id("topic"),
        "--no-comments",
        "--json",
    ]);
    // The forge serves neither PR whole, so the report comes with a failure.
    let shown = details(&refused_json("view", &output));
    let relations: Vec<_> = (shown.as_array().unwrap().iter())
        .map(|item| (item["url"].clone(), item["relations"].clone()))
        .collect();
    assert_eq!(
        relations,
        [
            (
                json!(format!("{}/pulls/8", fixture.web)),
                json!(["assigned"])
            ),
            (
                json!(format!("{}/pulls/10", fixture.web)),
                json!(["related"])
            ),
        ],
        "{shown}"
    );
}

#[test]
fn the_current_pr_selects_the_linked_pull_for_actions_and_space_lookup() {
    let fixture = Fixture::new(Forge::GitHub, "");
    fixture.respond(json!({
        "GET repos/team/project/pulls/8": {"body": pull(8, "open", "Fix", &[])},
        "PATCH repos/team/project/pulls/8": {"body": pull(8, "closed", "Fix", &[])},
    }));
    for args in [
        &["view", "pr./labels"][..],
        &["review", "request", "--pr", "pr."],
        &["review", "request", "pr."],
        &["start", "--pr", "pr."],
        &["ci", "ls", "--pr", "pr."],
        &["progress", "--remove-blocker", "pr."],
        &["start", "--add-blocker", "pr."],
    ] {
        let missing = fixture.run_in_topic(args);
        assert!(!missing.status.success(), "{args:?} {}", printed(&missing));
        let error = printed(&missing).to_string();
        assert!(error.contains("links no PR"), "{args:?} {error}");
    }

    let topic = fixture.id("topic");
    fixture.ok(&["link", "pr8", "assigned", "--space", &topic]);
    fixture.ok(&["set", "r1", "--add-label", "ios"]);
    let linked = fixture.ok_in_topic(&["view", "pr8/s/labels"]);
    assert_eq!(linked, fixture.ok_in_topic(&["view", "s./labels"]));
    let report = fixture.ok_in_topic(&["view", "pr./labels"]);
    for path in ["r:ios/pr8/labels", "s./pr/labels", "r:ios/s/pr/labels"] {
        let related = fixture.ok_in_topic(&["view", path]);
        assert_eq!(related["entities"], report["entities"], "{path}");
    }
    let unrelated = fixture.ok_in_topic(&["view", "r:other/pr/labels"]);
    assert_eq!(unrelated["entities"], json!([]), "{unrelated}");
    assert_eq!(report["entities"][0]["selector"], "r1/pr8", "{report}");
    assert_eq!(
        report["entities"][0]["labels"]["open"],
        json!(["state"]),
        "{report}"
    );
    let closed = fixture.ok_in_topic(&["pr", "close", "pr."]);
    assert_eq!(
        closed["url"], "https://github.com/team/project/pull/8",
        "{closed}"
    );
    assert_eq!(
        writes(&fixture),
        [json!(["PATCH repos/team/project/pulls/8", {"state": "closed"}])]
    );
    let renamed = fixture.ok_in_topic(&["set", "--pr", "pr.", "--name", "reviewed"]);
    assert_eq!(renamed["id"], topic, "{renamed}");
}

#[test]
fn pr_and_issue_commands_act_on_linked_or_named_items() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let endpoint = "repos/team/project/pulls/8";
    let issue = json!({"number": 3, "title": "Bug", "state": "open", "labels": []});
    fixture.respond(json!({
        format!("GET {endpoint}"): {"body": pull(8, "open", "Fix", &["ready"])},
        format!("PATCH {endpoint}"): {"body": {}},
        "PUT repos/team/project/issues/8/labels": {"body": []},
        "POST graphql": {"body": {"data": {}}},
        "GET repos/team/project/issues/3": {"body": issue},
        "POST repos/team/project/issues/3/comments": {"body": {}},
    }));
    fixture.ok(&["link", "pr8", "assigned", "--space", &fixture.id("topic")]);
    fixture.requests();

    let nothing = fixture.run(&["pr", "edit", "--space", &fixture.id("topic")]);
    assert!(!nothing.status.success(), "{}", printed(&nothing));
    let edited = fixture.ok(&[
        "pr",
        "edit",
        "--space",
        &fixture.id("topic"),
        "--title=-New",
        "--add-label",
        "ready",
        "--draft",
    ]);
    assert_eq!(edited["url"], "https://github.com/team/project/pull/8");
    let changes = writes(&fixture);
    assert_eq!(changes.len(), 3, "{changes:?}");
    assert_eq!(
        changes[..2],
        [
            json!([format!("PATCH {endpoint}"), {"title": "-New"}]),
            json!(["PUT repos/team/project/issues/8/labels", {"labels": ["ready"]}]),
        ]
    );
    assert_eq!(changes[2][0], "POST graphql");

    let note = fixture.root.path().join("note.md");
    fs::write(&note, "Seen twice\n").unwrap();
    let commented = fixture.ok_in_topic(&["send", "i3", "--body-file", note.to_str().unwrap()]);
    assert_eq!(commented["url"], "https://github.com/team/project/issues/3");
    assert_eq!(
        writes(&fixture),
        [json!(["POST repos/team/project/issues/3/comments", {"body": "Seen twice\n"}])]
    );

    let shoal = support::shoal_binary();
    let merge = ["merge", "pr", "--method", "rebase"];
    let scoped = fixture.run(
        &[
            &["run", "--workspace", &fixture.id("topic"), "--", shoal][..],
            &merge,
        ]
        .concat(),
    );
    assert_eq!(scoped.status.code(), Some(2), "{}", printed(&scoped));
    assert_eq!(writes(&fixture), Vec::<Value>::new());
}

#[test]
fn issue_edits_set_assignees_and_milestones_that_views_show() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let issue = |assignees: &[&str], milestone: Value| {
        json!({"number": 3, "title": "Bug", "state": "open", "labels": [], "body": "",
            "user": {"login": "ann"}, "created_at": "t0", "pull_request": null,
            "assignees": assignees.iter().map(|login| json!({"login": login})).collect::<Vec<_>>(),
            "milestone": milestone})
    };
    fixture.respond(json!({
        "GET repos/team/project/issues/3": [
            {"body": issue(&["kim"], Value::Null)},
            {"body": issue(&["sam"], json!({"id": 9, "title": "v2"}))},
        ],
        "GET repos/team/project/milestones?state=all&limit=50&page=1":
            {"body": [{"id": 8, "title": "v1"}, {"id": 9, "title": "v2"}]},
        "PATCH repos/team/project/issues/3": {"body": {}},
    }));
    let edited = fixture.ok(&[
        "issue",
        "edit",
        "3",
        "--space",
        &fixture.id("topic"),
        "--add-assignee",
        "sam",
        "--remove-assignee",
        "kim",
        "--milestone",
        "v2",
    ]);
    assert_eq!(edited["assignees"], json!(["sam"]), "{edited}");
    assert_eq!(edited["milestone"], "v2");
    let patch: Vec<_> = fixture
        .requests()
        .into_iter()
        .filter(|request| request[0] == "PATCH repos/team/project/issues/3")
        .map(|request| request[1].clone())
        .collect();
    assert_eq!(patch, [json!({"assignees": ["sam"], "milestone": 9})]);

    fixture.respond(json!({
        "GET repos/team/project/issues/3": {"body": issue(&["sam"], json!({"id": 9, "title": "v2"}))},
    }));
    let args = [
        "view",
        "i3",
        "--space",
        &fixture.id("topic"),
        "--no-comments",
    ];
    let view = &details(&fixture.ok(&args))[0];
    assert_eq!(
        (&view["assignees"], &view["milestone"]),
        (&json!(["sam"]), &json!("v2")),
        "{view}"
    );

    let both = fixture.run(&[
        "issue",
        "edit",
        "3",
        "--space",
        &fixture.id("topic"),
        "--milestone",
        "v2",
        "--clear-milestone",
    ]);
    assert!(!both.status.success());
}

#[test]
fn issues_open_with_labels_and_link_on_request() {
    for forge in [Forge::GitHub, Forge::Forgejo] {
        let fixture = Fixture::new(forge, "");
        let created = json!({"number": 40, "title": "Flaky", "state": "open",
            "labels": [{"name": "bug"}]});
        fixture.respond(json!({
            "POST repos/team/project/issues": {"status": 201, "body": {"number": 40}},
            "PUT repos/team/project/issues/40/labels": {"body": []},
            "GET repos/team/project/issues/40": match forge {
                Forge::GitHub => json!([{"body": created}]),
                Forge::Forgejo => json!([
                    {"body": {"number": 40, "title": "Flaky", "state": "open", "labels": []}},
                    {"body": created},
                ]),
            },
        }));
        let link = if forge == Forge::GitHub {
            &["--link"][..]
        } else {
            &[]
        };
        let open = [
            "issue",
            "open",
            "--space",
            &fixture.id("topic"),
            "--title",
            "Flaky",
            "--label",
            "bug",
        ];
        let opened = fixture.ok(&[&open[..], link].concat());
        let url = format!("{}/issues/40", fixture.web);
        assert_eq!(opened["url"], url);
        assert_eq!(opened["labels"], json!(["bug"]));
        assert_eq!(opened["created"], true);
        assert_eq!(opened["linked"], forge == Forge::GitHub);
        let links = &fixture.space(&fixture.id("topic"))["links"];
        let item = json!([{"kind": "issue", "url": url, "title": "Flaky"}]);
        let (opened, issues) = match forge == Forge::GitHub {
            true => (json!([]), item),
            false => (item, json!([])),
        };
        assert_eq!((&links["opened"], &links["issues"]), (&opened, &issues));
        let sent: Vec<_> = fixture
            .requests()
            .into_iter()
            .filter(|request| !request[0].as_str().unwrap().starts_with("GET"))
            .map(|request| (request[0].clone(), request[1].clone()))
            .collect();
        match forge {
            Forge::GitHub => {
                assert_eq!(
                    sent,
                    [(
                        json!("POST repos/team/project/issues"),
                        json!({"title": "Flaky", "body": "", "labels": ["bug"]})
                    )]
                );
                let links = &fixture.space(&fixture.id("topic"))["links"];
                assert_eq!(links["issues"][0]["url"], url);
                assert_eq!(links["issues"][0]["title"], "Flaky");
            }
            Forge::Forgejo => assert_eq!(
                sent,
                [
                    (
                        json!("POST repos/team/project/issues"),
                        json!({"title": "Flaky", "body": ""})
                    ),
                    (
                        json!("PUT repos/team/project/issues/40/labels"),
                        json!({"labels": ["bug"]})
                    ),
                ]
            ),
        }
    }
}

#[test]
fn pr_open_pushes_creates_and_links_or_finds_the_open_pr() {
    for forge in [Forge::GitHub, Forge::Forgejo] {
        let fixture = Fixture::new(forge, "");
        let root = fixture.root.path();
        let remote = root.join("remote.git");
        git(root, &["init", "--bare", "-q", remote.to_str().unwrap()]);
        git(
            &fixture.repo,
            &["config", "remote.origin.pushurl", remote.to_str().unwrap()],
        );
        let list = match forge {
            Forge::GitHub => "GET repos/team/project/pulls?state=open&head=team%3Atopic",
            Forge::Forgejo => "GET repos/team/project/pulls?state=open&limit=50&page=1",
        };
        fixture.respond(json!({
            "GET repos/team/project/issues/34": {"body": {"number": 34, "state": "open",
                "title": "Fix API timeout", "body": "", "labels": []}},
            list: {"body": []},
            "POST repos/team/project/pulls": {"status": 201, "body": {"number": 9}},
            "GET repos/team/project/pulls/9": {"body": pull(9, "open", "Fix", &[])},
        }));
        let expected = if forge == Forge::GitHub {
            fixture.ok(&["link", "i34", "assigned", "--space", &fixture.id("topic")]);
            json!({"title": "Fix API timeout", "body": "Closes #34", "head": "topic",
                "base": "main", "draft": false})
        } else {
            json!({"title": "initial", "body": "", "head": "topic", "base": "main"})
        };
        fixture.requests();

        let opened = fixture.ok(&["pr", "open", "--workspace", &fixture.id("topic")]);
        let url = format!(
            "{}/{}/9",
            fixture.web,
            if forge == Forge::GitHub {
                "pull"
            } else {
                "pulls"
            }
        );
        assert_eq!(opened["url"], url);
        assert_eq!(
            (&opened["created"], &opened["linked"]),
            (&json!(true), &json!(true))
        );
        let created = fixture
            .requests()
            .into_iter()
            .find(|request| request[0] == "POST repos/team/project/pulls")
            .unwrap();
        assert_eq!(created[1], expected);
        let path = fixture.space(&fixture.id("topic"))["path"].clone();
        assert_eq!(
            git(&remote, &["rev-parse", "refs/heads/topic"]),
            git(Path::new(path.as_str().unwrap()), &["rev-parse", "HEAD"])
        );
        let links = fixture.space(&fixture.id("topic"))["links"]["prs"].clone();
        assert_eq!(links, json!([{"kind": "pr", "url": url, "title": "Fix"}]));

        fixture.ok(&["unlink", "pr", "assigned", "--space", &fixture.id("topic")]);
        let mut responses: Value =
            serde_json::from_str(&fs::read_to_string(root.join("forge/responses.json")).unwrap())
                .unwrap();
        let mut fork = pull(5, "open", "Fork", &[]);
        fork["head"]["repo"]["full_name"] = json!("someone/project");
        responses[list] = json!({"body": [fork, pull(9, "open", "Fix", &[])]});
        fixture.respond(responses);
        let found = fixture.ok(&["pr", "open", "--workspace", &fixture.id("topic")]);
        assert_eq!(
            (&found["url"], &found["created"]),
            (&json!(url), &json!(false))
        );
        assert!(
            !fixture
                .requests()
                .iter()
                .any(|request| request[0] == "POST repos/team/project/pulls")
        );
    }
}

#[test]
fn pr_open_pushes_to_a_fork_and_opens_the_pr_from_it() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let root = fixture.root.path();
    let fork = root.join("fork.git");
    git(root, &["init", "--bare", "-q", fork.to_str().unwrap()]);
    let config = |args: &[&str]| git(&fixture.repo, args);
    config(&[
        "remote",
        "add",
        "fork",
        "https://github.com/someone/project",
    ]);
    config(&["config", "remote.fork.pushurl", fork.to_str().unwrap()]);
    config(&["config", "remote.pushDefault", "fork"]);
    let mut opened = pull(9, "open", "initial", &[]);
    opened["head"]["repo"]["full_name"] = json!("someone/project");
    fixture.respond(json!({
        "GET repos/team/project/pulls?state=open&head=someone%3Atopic": {"body": []},
        "POST repos/team/project/pulls": {"status": 201, "body": {"number": 9}},
        "GET repos/team/project/pulls/9": {"body": opened},
    }));
    fixture.requests();

    let result = fixture.ok(&["pr", "open", "--workspace", &fixture.id("topic")]);
    assert_eq!(result["created"], json!(true));
    let created = fixture
        .requests()
        .into_iter()
        .find(|request| request[0] == "POST repos/team/project/pulls")
        .unwrap();
    assert_eq!(created[1]["head"], "someone:topic");
    let path = fixture.space(&fixture.id("topic"))["path"].clone();
    assert_eq!(
        git(&fork, &["rev-parse", "refs/heads/topic"]),
        git(Path::new(path.as_str().unwrap()), &["rev-parse", "HEAD"])
    );
}

#[test]
fn pr_open_refuses_unverified_or_switched_worktrees_before_pushing() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let root = fixture.root.path();
    let remote = root.join("remote.git");
    git(root, &["init", "--bare", "-q", remote.to_str().unwrap()]);
    git(
        &fixture.repo,
        &["config", "remote.origin.pushurl", remote.to_str().unwrap()],
    );
    let workspace = fixture.space(&fixture.id("topic")).clone();
    let path = Path::new(workspace["path"].as_str().unwrap());
    let refused = || {
        let output = fixture.run(&["pr", "open", "--workspace", &fixture.id("topic")]);
        assert!(!output.status.success(), "{}", printed(&output));
        let pushed = support::isolated(root, "git")
            .args([
                "-C",
                remote.to_str().unwrap(),
                "rev-parse",
                "-q",
                "--verify",
            ])
            .arg("refs/heads/topic")
            .output()
            .unwrap();
        assert!(!pushed.status.success());
        assert!(fixture.requests().is_empty());
    };
    let marker =
        Path::new(workspace["checkout"]["git_dir"].as_str().unwrap()).join("shoal-workspace");
    let owner = fs::read_to_string(&marker).unwrap();
    fs::write(&marker, "another-workspace\n").unwrap();
    refused();
    fs::write(&marker, owner).unwrap();
    git(path, &["switch", "-q", "--detach"]);
    refused();
}

#[test]
fn an_unconfirmed_github_merge_fails_and_keeps_the_branch() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let endpoint = "repos/team/project/pulls/8";
    fixture.respond(json!({
        format!("GET {endpoint}"): {"body": pull(8, "open", "Fix", &[])},
        format!("PUT {endpoint}/merge"): {"body": {"merged": false,
            "message": "Head branch was modified"}},
        "DELETE repos/team/project/git/refs/heads/topic": {"status": 204},
    }));
    let output = fixture.run(&[
        "merge",
        "8",
        "--space",
        &fixture.id("topic"),
        "--method",
        "squash",
        "--delete-branch",
    ]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Head branch was modified"),
        "{}",
        printed(&output)
    );
    let sent: Vec<_> = fixture
        .requests()
        .into_iter()
        .map(|request| request[0].clone())
        .collect();
    assert_eq!(
        sent,
        [
            json!(format!("GET {endpoint}")),
            json!(format!("PUT {endpoint}/merge"))
        ]
    );
    assert!(
        !fixture
            .events()
            .iter()
            .any(|event| event["kind"] == "item_changed")
    );
}

#[test]
fn auto_merges_are_scheduled_and_cancelled_with_the_merge_command() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let endpoint = "repos/team/project/pulls/8";
    let responses = |read: Value| {
        json!({
            format!("GET {endpoint}"): read,
            format!("POST {endpoint}/merge"): {"body": {}},
            format!("DELETE {endpoint}/merge"): {"status": 204},
        })
    };
    let open = json!({"body": pull(8, "open", "Fix", &[])});
    fixture.respond(responses(open.clone()));
    let merge = |args: &[&str]| {
        let output =
            fixture.run(&[&["merge", "8", "--space", &fixture.id("topic")], args].concat());
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        (output.status.success(), text)
    };
    let (ok, text) = merge(&["--auto", "--method", "squash"]);
    assert!(ok, "{text}");
    let (ok, text) = merge(&["--cancel-auto"]);
    assert!(ok, "{text}");
    let sent: Vec<_> = fixture
        .requests()
        .into_iter()
        .filter(|request| !request[0].as_str().unwrap().starts_with("GET"))
        .map(|request| json!([request[0], request[1]]))
        .collect();
    assert_eq!(
        sent,
        [
            json!([format!("POST {endpoint}/merge"), {"Do": "squash",
                "delete_branch_after_merge": false, "head_commit_id": "head",
                "merge_when_checks_succeed": true}]),
            json!([format!("DELETE {endpoint}/merge"), null]),
        ]
    );
    let merged = json!({"body": pull(8, "merged", "Fix", &[])});
    fixture.respond(responses(json!([open, merged])));
    let (ok, text) = merge(&["--auto", "--method", "merge"]);
    assert!(ok && text.starts_with("PR merged: "), "{text}");

    fixture.requests();
    for refused in [
        &["--push"][..],
        &["--cancel-auto", "--method", "squash"],
        &["--cancel-auto", "--auto"],
    ] {
        assert!(!merge(refused).0, "{refused:?}");
    }
    assert!(fixture.requests().is_empty());
}

#[test]
fn a_space_with_one_open_pr_merges_it_by_the_repositorys_default_style() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let endpoint = "repos/team/project/pulls/8";
    fixture.respond(json!({
        format!("GET {endpoint}"): {"body": pull(8, "open", "Fix", &[])},
        "GET repos/team/project": {"body": {"default_branch": "main",
            "default_merge_style": "rebase-merge"}},
        format!("POST {endpoint}/merge"): {"body": {}},
    }));
    fixture.link_before_discussion(&["link", "pr8", "assigned", "--space", &fixture.id("topic")]);
    let refused = fixture.run(&["merge", "--space", &fixture.id("topic"), "--push"]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    fixture.requests();
    let merged = fixture.run(&["merge", "--space", &fixture.id("topic"), "--yes"]);
    assert!(merged.status.success(), "{}", printed(&merged));
    let sent: Vec<_> = (fixture.requests().into_iter())
        .filter(|request| request[0].as_str().unwrap().starts_with("POST"))
        .map(|request| json!([request[0], request[1]]))
        .collect();
    assert_eq!(
        sent,
        [
            json!([format!("POST {endpoint}/merge"), {"Do": "rebase-merge",
            "delete_branch_after_merge": false, "head_commit_id": "head"}])
        ]
    );
}

#[test]
fn lists_search_through_the_forge_as_the_user_or_the_scoped_agent() {
    let fixture = Fixture::new(Forge::GitHub, "");
    fixture.respond(json!({
        github_text_search("repo:team/project is:issue is:open flaky watch", 1):
            {"body": {"items": [{"number": 40, "title": "Flaky watch", "state": "open",
                "labels": [{"name": "bug"}]}]}},
    }));
    let listed = fixture.ok_in_topic(&["issue", "ls", "flaky", "watch"]);
    assert_eq!(
        listed,
        json!([{"kind": "issue", "number": 40, "url": format!("{}/issues/40", fixture.web),
            "title": "Flaky watch", "state": "open", "labels": ["bug"], "assignees": [],
            "milestone": null}])
    );
    let output = fixture.run_in_topic(&["issue", "ls", "flaky", "watch"]);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "i40  open    Flaky watch  [bug]\n"
    );
    for filter in [&["--label", ""][..], &["--author", " "], &[" "]] {
        let output = fixture
            .command()
            .current_dir(fixture.root.path())
            .args(["issue", "ls"])
            .args(filter)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("cannot be empty"), "{filter:?}: {stderr}");
    }
    for args in [
        &["issue", "ls"][..],
        &["forge", "api", "repos/{owner}/{repo}"],
    ] {
        let output = fixture
            .command()
            .current_dir(fixture.root.path())
            .args(args)
            .args(["--repo", "team/../tool"])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("names no repository"), "{args:?}: {stderr}");
    }
    let output = fixture
        .command()
        .current_dir(fixture.root.path())
        .args(["issue", "ls"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", printed(&output));
    let output = fixture
        .command()
        .current_dir(fixture.root.path())
        .args(["--json", "issue", "ls", "--repo", "repo", "flaky", "watch"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let pages: serde_json::Map<String, Value> = (0..4)
        .map(|page| {
            let items: Vec<Value> = (1..=100)
                .map(|number| {
                    json!({"number": page * 100 + number, "title": "x".repeat(250),
                        "state": "open", "labels": [{"name": "bug"}]})
                })
                .collect();
            let key = github_search("repo:team/project is:issue is:open", page + 1);
            (key, json!({"body": {"items": items}}))
        })
        .collect();
    fixture.respond(Value::Object(pages));
    let listed = fixture.ok_in_topic(&["issue", "ls", "--limit", "400"]);
    let numbers: Vec<u64> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["number"].as_u64().unwrap())
        .collect();
    assert_eq!(numbers, (1..=400).collect::<Vec<_>>());

    let fixture = Fixture::new(Forge::Forgejo, AGENT_TOKEN);
    // Forgejo's issue search lists PRs without their branches, so each is read.
    let search = "GET repos/team/project/issues?type=pulls&state=closed&labels=bug&created_by=dev&q=crash&sort=relevance&limit=50&page=1";
    fixture.respond(json!({
        search: {"body": [{"number": 8, "pull_request": {}}, {"number": 9, "pull_request": {}}]},
        "GET repos/team/project/pulls/8": {"body": pull(8, "merged", "Fix crash", &["bug"])},
        "GET repos/team/project/pulls/9": {"body": pull(9, "closed", "Crash", &["bug"])},
    }));
    let listed = fixture.ok_in_topic(&[
        "pr", "ls", "--state", "closed", "--label", "bug", "--author", "dev", "--limit", "1",
        "crash",
    ]);
    assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(listed[0]["state"], "merged");
    assert_eq!(
        listed[0]["pr"],
        json!({"head": "topic", "base": "main", "draft": false, "head_commit": "head"})
    );
    let requests = fixture.requests();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(
        requests
            .iter()
            .all(|request| request[2] == "token usertoken")
    );

    let scope = fixture.ok(&["internal", "env", &fixture.id("topic")])["SHOAL_SCOPE_TOKEN"]
        .as_str()
        .unwrap()
        .to_owned();
    let method = json!({"list_items": {"space": {"space": fixture.id("topic")}, "kind": "pr",
        "search": {"state": "closed", "labels": ["bug"], "author": "dev", "text": "crash",
            "matching": "both", "limit": 5}}});
    let result = fixture.request_as(method, Some(&scope));
    assert_eq!(result["type"], "items", "{result}");
    assert_eq!(result["data"].as_array().unwrap().len(), 2);
    let requests = fixture.requests();
    assert_eq!(requests.len(), 3, "{requests:?}");
    assert!(
        requests
            .iter()
            .all(|request| request[2] == "token agenttoken")
    );
}

#[test]
fn lists_search_another_repository_with_the_same_filters() {
    let fixture = Fixture::new(Forge::Forgejo, AGENT_TOKEN);
    let search = "GET repos/team/tool/issues?type=issues&state=all&labels=bug&q=crash&sort=relevance&limit=50&page=1";
    fixture.respond(json!({
        search: {"body": [{"number": 5, "title": "Crash", "state": "closed",
            "labels": [{"name": "bug"}]}]},
    }));
    let list = [
        "issue",
        "ls",
        "--repo",
        "team/tool",
        "--state",
        "all",
        "--label",
        "bug",
        "crash",
    ];
    let listed = fixture.ok_in_topic(&list);
    let url = fixture.web.replace("team/project", "team/tool") + "/issues/5";
    assert_eq!(listed[0]["url"], url, "{listed}");
    assert_eq!(scoped(&fixture, &list)[0]["url"], url);
    let tool = fixture.web.replace("team/project", "team/tool");
    let mut by_url = list;
    by_url[3] = &tool;
    let mut outside = fixture.command();
    outside.current_dir(fixture.root.path());
    assert_eq!(fixture.ok_from(&mut outside, &by_url)[0]["url"], url);
    assert_eq!(
        fixture.requests(),
        [
            json!([search, null, "token usertoken"]),
            json!([search, null, "token agenttoken"]),
            json!([search, null, "token usertoken"]),
        ]
    );
}

#[test]
fn issue_open_with_link_assigns_the_issue_after_the_one_linked() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let created = json!({"number": 40, "title": "Follow-up", "state": "open", "labels": []});
    fixture.respond(json!({
        "GET repos/team/project/issues/34": {"body": {"number": 34, "state": "open",
            "title": "Assignment", "body": "", "labels": []}},
        "POST repos/team/project/issues": {"status": 201, "body": {"number": 40}},
        "GET repos/team/project/issues/40": {"body": created},
    }));
    fixture.ok(&["link", "i34", "assigned", "--space", &fixture.id("topic")]);
    let opened = fixture.ok(&[
        "issue",
        "open",
        "--space",
        &fixture.id("topic"),
        "--title",
        "Follow-up",
        "--link",
    ]);
    assert_eq!(opened["linked"], true, "{opened}");
    let links = &fixture.space(&fixture.id("topic"))["links"];
    let numbers: Vec<_> = (links["issues"].as_array().unwrap().iter())
        .map(|issue| {
            issue["url"]
                .as_str()
                .unwrap()
                .rsplit('/')
                .next()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(numbers, ["34", "40"], "{links}");
}

#[test]
fn scoped_check_logs_resolve_web_indices_and_use_the_agent_account() {
    let fixture = Fixture::new(Forge::Forgejo, AGENT_TOKEN);
    let mut responses = failed_check_responses();
    fixture.respond(responses.clone());
    let exported = fixture.ok(&["internal", "env", &fixture.id("topic")]);
    let scope = exported["SHOAL_SCOPE_TOKEN"].as_str().unwrap();
    let method = json!({"check_log": {"space": {"space": fixture.id("topic")}, "selection": {"kind": "pr", "input": "8"}, "check": "rust"}});
    let result = fixture.request_as(method.clone(), Some(scope));
    assert_eq!(result["type"], "check_log", "{result}");
    assert_eq!(result["data"]["failure"]["step"], "Main Test");
    assert_eq!(
        result["data"]["job_url"],
        format!("{}/actions/runs/2765/jobs/1", fixture.web)
    );
    assert_eq!(result["data"]["truncated"], false);
    let text = result["data"]["text"].as_str().unwrap();
    assert!(text.contains("assertion failed"), "{text}");
    // The step comes from the log where the server lists no job steps, as
    // before Forgejo 17.
    let requests = fixture.requests();
    assert_eq!(requests.len(), 6);
    assert!(
        requests
            .iter()
            .all(|request| request[2] == "token agenttoken"),
        "{requests:?}"
    );
    assert_eq!(
        (&requests[4][0], &requests[5][0]),
        (
            &json!("GET repos/team/project/actions/jobs/18345/logs"),
            &json!("GET repos/team/project/actions/jobs/18345")
        )
    );

    responses["GET repos/team/project/commits/head/statuses?limit=50&page=1"]["body"][0]["status"] =
        json!("success");
    fixture.respond(responses.clone());
    let result = fixture.request_as(method.clone(), Some(scope));
    assert_eq!(result["type"], "error", "{result}");
    assert_eq!(fixture.requests().len(), 2);

    fixture.started(&[
        fixture.repo.to_str().unwrap(),
        "--branch",
        "other",
        "--base",
        "HEAD",
    ]);
    let mut other = method.clone();
    other["check_log"]["space"]["space"] = json!(fixture.id("other"));
    assert_eq!(
        fixture.request_as(other, Some(scope))["data"]["code"],
        "scope_denied"
    );
    let mut other = method.clone();
    other["check_log"]["selection"]["input"] =
        json!("https://elsewhere.example/team/project/pulls/8");
    let read = fixture.request_as(other, Some(scope));
    assert_ne!(read["data"]["code"], "scope_denied", "{read}");
    let asked = fixture.requests();
    assert!(
        asked.iter().any(|request| request[0] == "GET meta"),
        "{asked:?}"
    );

    responses["GET repos/team/project/commits/head/statuses?limit=50&page=1"]["body"][0]["status"] =
        json!("failure");
    responses["GET repos/team/project/actions/jobs/18345/logs"] =
        json!({"status": 404, "body": {"message": "logs unavailable"}});
    fixture.respond(responses);
    let result = fixture.request_as(method, Some(scope));
    assert_eq!(result["type"], "error", "{result}");
}

fn failed_check_responses() -> Value {
    let target = "/team/project/actions/runs/2765/jobs/1";
    json!({
        "GET repos/team/project/pulls/8": {"body": {"head": {"sha": "head"}}},
        "GET repos/team/project/commits/head/statuses?limit=50&page=1": {"body": [
            {"context": "rust", "status": "failure", "target_url": target},
            {"context": "rust", "status": "success", "target_url": "/old"}
        ]},
        "GET repos/team/project/actions/runs?run_number=2765": {"body": {"workflow_runs": [
            {"id": 9331, "index_in_repo": 2765, "commit_sha": "head"}
        ]}},
        "GET repos/team/project/actions/runs/9331/jobs": {"body": [
            {"id": 18344, "run_id": 9331, "status": "success"},
            {"id": 18345, "run_id": 9331, "status": "failure", "task_id": 9850}
        ]},
        "GET repos/team/project/actions/jobs/18345/logs": {"body": "⭐ Run Main Test\nassertion failed\n⚙️ [runner]: exitcode '1': failure\n"}
    })
}

#[test]
fn check_logs_read_github_and_gitlab_jobs_as_the_agent_and_refuse_external_checks() {
    for gitlab in [false, true] {
        let config =
            format!("{AGENT_TOKEN}[machine.forges.\"gitlab.com\"]\nagent_token = \"agenttoken\"\n");
        let fixture = Fixture::new(Forge::GitHub, &config);
        let external = "https://coverage.example/7";
        let (job, log, responses) = if gitlab {
            git(
                &fixture.repo,
                &[
                    "remote",
                    "set-url",
                    "origin",
                    "git@gitlab.com:team/project.git",
                ],
            );
            let project = "projects/team%2Fproject";
            let job = "https://gitlab.com/team/project/-/jobs/56";
            let log = format!("GET {project}/jobs/56/trace");
            let responses = json!({
                format!("GET {project}/merge_requests/8"): {"body": {"iid": 8, "title": "Fix",
                    "state": "opened", "description": "", "labels": [], "source_branch": "topic",
                    "target_branch": "main", "draft": false, "sha": "head",
                    "source_project_id": 1, "target_project_id": 1}},
                format!("GET {project}/repository/commits/head/statuses?per_page=100&page=1"): {"body": [
                    {"id": 1, "name": "rust", "status": "success", "target_url": job},
                    {"id": 2, "name": "rust", "status": "failed", "target_url": job},
                    {"id": 3, "name": "coverage", "status": "failed", "target_url": external}
                ]},
                log.clone(): {"body": "assertion failed\n"},
            });
            (job, log, responses)
        } else {
            let job = "https://github.com/team/project/actions/runs/12/job/34";
            let log = "GET repos/team/project/actions/jobs/34/logs".to_owned();
            let mut open = pull(8, "open", "Fix", &[]);
            open["head"]["sha"] = json!("head");
            let responses = json!({
                "GET repos/team/project/pulls/8": {"body": open},
                "GET repos/team/project/commits/head/check-runs?filter=latest&per_page=100": {"body": {
                    "total_count": 1, "check_runs": [
                        {"name": "rust", "status": "completed", "conclusion": "failure", "details_url": job}
                    ]}},
                "GET repos/team/project/commits/head/status?per_page=100": {"body": {
                    "total_count": 1, "statuses": [
                        {"context": "coverage", "state": "failure", "target_url": external}
                    ]}},
                log.clone(): {"body": "assertion failed\n"},
            });
            (job, log, responses)
        };
        fixture.respond(responses);
        let read = ["view", "pr8", "--space", &fixture.id("topic"), "--check"];
        let result = fixture.ok(&[&read[..], &["rust"]].concat());
        assert_eq!(result["job_url"], job, "{result}");
        assert_eq!(result["text"], "assertion failed\n", "{result}");
        let requests = fixture.requests();
        assert_eq!(requests.last().unwrap()[0], log.as_str());
        assert!(
            requests
                .iter()
                .all(|request| request[2] == "Bearer agenttoken"),
            "{requests:?}"
        );

        let output = fixture.run(&[&read[..], &["coverage"]].concat());
        assert!(!output.status.success(), "{}", printed(&output));
        assert!(
            !fixture.requests().iter().any(|request| request[0]
                .as_str()
                .unwrap()
                .ends_with("/logs")
                || request[0].as_str().unwrap().ends_with("/trace"))
        );
    }
}

#[test]
fn view_prints_check_logs_and_reports_lookup_errors() {
    for available in [true, false] {
        let fixture = Fixture::new(Forge::Forgejo, "");
        let mut responses = failed_check_responses();
        if !available {
            responses["GET repos/team/project/actions/jobs/18345/logs"] =
                json!({"status": 404, "body": {"message": "logs unavailable"}});
        }
        fixture.respond(responses);
        if available {
            let log = fixture.ok(&[
                "view",
                "pr8",
                "--space",
                &fixture.id("topic"),
                "--check",
                "rust",
            ]);
            assert_eq!(log["failure"]["step"], "Main Test");
        } else {
            let result = fixture.run(&[
                "view",
                "pr8",
                "--space",
                &fixture.id("topic"),
                "--check",
                "rust",
            ]);
            assert!(!result.status.success());
        }
    }
}

#[test]
fn check_logs_are_read_from_a_registered_checkout_as_its_agent_account() {
    let fixture = Fixture::new(Forge::Forgejo, AGENT_TOKEN);
    let mut responses = failed_check_responses();
    responses["GET repos/team/project/pulls/8"]["body"] = json!({
        "number": 8, "title": "Fix crash", "state": "open",
        "head": {"sha": "head", "ref": "topic", "repo": {"full_name": "team/project"}},
        "base": {"ref": "main"}, "mergeable": true
    });
    responses["GET repos/team/project/commits/head/status?limit=50"] = json!({"body": {
        "total_count": 1, "statuses": [{"context": "rust", "status": "failure"}]
    }});
    responses["GET repos/team/project/pulls/8/reviews?limit=50&page=1"] = json!({"body": []});
    responses["GET repos/team/project/issues/8/timeline?limit=50&page=1"] = json!({"body": []});
    fixture.respond(responses);
    let in_checkout = |args: &[&str]| {
        let output = (fixture.command().current_dir(&fixture.repo))
            .arg("--json")
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {}", printed(&output));
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let agent_read_log = |fixture: &Fixture| {
        fixture.requests().iter().any(|request| {
            request[0] == "GET repos/team/project/actions/jobs/18345/logs"
                && request[2] == "token agenttoken"
        })
    };

    let views = details(&in_checkout(&["view", "pr8", "--no-comments"]));
    let logs = views[0]["check_logs"].as_array().unwrap();
    assert_eq!(logs.len(), 1, "{views}");
    assert_eq!(logs[0]["failure"]["step"], "Main Test");
    assert!(agent_read_log(&fixture));
    let log = in_checkout(&["view", "pr8", "--check", "rust"]);
    assert_eq!(log["failure"]["step"], "Main Test", "{log}");
    assert!(agent_read_log(&fixture));
    let repo = fixture.repo.to_str().unwrap();
    let log = fixture.ok(&["view", "pr8", "--check", "rust", "--repo", repo]);
    assert_eq!(log["failure"]["step"], "Main Test", "{log}");
    let output = (fixture.command().current_dir(&fixture.repo))
        .args(["view", "pr", "--check", "rust"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", printed(&output));
}

#[test]
fn view_automatically_includes_failed_logs() {
    view_automatically_includes_failed_logs_and_leaves_successful_checks_quiet("failure");
}

#[test]
fn view_reports_failed_logs_it_cannot_read() {
    view_automatically_includes_failed_logs_and_leaves_successful_checks_quiet("unavailable");
}

#[test]
fn view_leaves_successful_checks_quiet() {
    view_automatically_includes_failed_logs_and_leaves_successful_checks_quiet("success");
}

fn view_automatically_includes_failed_logs_and_leaves_successful_checks_quiet(outcome: &str) {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let mut responses = failed_check_responses();
    responses["GET repos/team/project/pulls/8"]["body"] = json!({
        "number": 8, "title": "Fix crash", "state": "open", "body": "PR description",
        "head": {"sha": "head", "ref": "topic", "repo": {"full_name": "team/project"}},
        "base": {"ref": "main"}, "mergeable": true
    });
    responses["GET repos/team/project/issues/8/comments"] =
        json!({"body": [{"body": "Please fix CI", "user": {"login": "reviewer"}}]});
    responses["GET repos/team/project/pulls/8/reviews?limit=50&page=1"] = json!({"body": []});
    responses["GET repos/team/project/issues/8/timeline?limit=50&page=1"] = json!({"body": []});
    if outcome == "unavailable" {
        responses["GET repos/team/project/actions/jobs/18345/logs"] =
            json!({"status": 404, "body": {"message": "logs unavailable"}});
    }
    let result = if outcome == "success" {
        "success"
    } else {
        "failure"
    };
    responses["GET repos/team/project/commits/head/status?limit=50"] = json!({"body": {
        "total_count": 3, "statuses": [
            {"context": "rust", "status": result},
            {"context": "gate", "status": "success"},
            {"context": "queued", "status": "pending"}
        ]
    }});
    fixture.respond(responses);
    fixture.ok(&["link", "pr8", "assigned", "--space", &fixture.id("topic")]);
    fixture.requests();
    let topic_id = fixture.id("topic");
    for no_comments in [false, true] {
        let mut args = vec!["view", "--space", &topic_id];
        if no_comments {
            args.push("--no-comments");
        }
        let views = details(&fixture.ok(&args));
        assert_eq!(views[0]["title"], "Fix crash");
        assert_eq!(views[0]["body"], "PR description");
        if !no_comments {
            assert_eq!(views[0]["comments"][0]["body"], "Please fix CI");
        }
        match outcome {
            "failure" => {
                let logs = views[0]["check_logs"].as_array().unwrap();
                assert_eq!(logs.len(), 1);
                assert_eq!(logs[0]["name"], "rust");
                assert_eq!(logs[0]["failure"]["step"], "Main Test");
                let text = logs[0]["text"].as_str().unwrap();
                assert!(text.contains("assertion failed"), "{text}");
            }
            "unavailable" => assert!(
                views[0]["errors"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|error| error.as_str().unwrap().contains("rust")),
                "{views}"
            ),
            _ => assert!(views[0].get("check_logs").is_none(), "{views}"),
        }
    }
    if outcome == "success" {
        assert!(
            !fixture
                .requests()
                .iter()
                .any(|request| request[0].as_str().unwrap().ends_with("/logs"))
        );
    }
}

#[test]
fn watch_reports_failed_steps_or_log_lookup_errors_without_hiding_comments() {
    for outcome in ["available", "unavailable", "external"] {
        let fixture = Fixture::new(Forge::Forgejo, "");
        let mut responses = failed_check_responses();
        let statuses = "GET repos/team/project/commits/head/statuses?limit=50&page=1";
        match outcome {
            "unavailable" => {
                responses["GET repos/team/project/actions/jobs/18345/logs"] =
                    json!({"status": 404, "body": {"message": "logs unavailable"}});
            }
            "external" => {
                responses[statuses]["body"][0]["target_url"] = json!("https://ci.example/build/1");
            }
            _ => {}
        }
        responses["GET repos/team/project/pulls/8"]["body"] = json!({
            "number": 8, "title": "Fix crash", "state": "open",
            "head": {"sha": "head", "ref": "topic", "repo": {"full_name": "team/project"}},
            "base": {"ref": "main"}, "mergeable": true
        });
        responses["GET repos/team/project/commits/head/status?limit=50"] = json!({"body": {
            "total_count": 1, "statuses": [{"context": "rust", "status": "failure"}]
        }});
        responses["GET repos/team/project/issues/8/comments?limit=50&page=1"] =
            json!({"body": [{"id": 1, "body": "A review is ready", "user": {"login": "bot"}}]});
        responses["GET repos/team/project/pulls/8/reviews?limit=50&page=1"] = json!({"body": []});
        fixture.respond(responses);
        let result = fixture.ok(&[
            "watch",
            "pr8",
            "--space",
            &fixture.id("topic"),
            "--timeout",
            "60",
        ]);
        let updates = result["updates"].as_array().unwrap();
        assert!(
            updates.iter().any(|update| update["kind"] == "comment"),
            "{result}"
        );
        let ci = updates
            .iter()
            .find(|update| update["kind"] == "ci_completed")
            .unwrap();
        let message = ci["message"].as_str().unwrap();
        match outcome {
            "external" => assert_eq!(message, "rust: failure"),
            "available" => assert!(message.contains("Main Test"), "{message}"),
            _ => assert!(message.contains("404"), "{message}"),
        }
        assert_eq!(ci["check"], json!({"name": "rust", "result": "failure"}));
    }
}

#[test]
fn status_finds_the_chats_that_link_a_pr() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let (mut agent, _) = fixture.run_chat("planning", &[]);
    fixture.respond(
        json!({"GET repos/team/project/pulls/12": {"body": pull(12, "open", "Fix", &[])}}),
    );
    fixture.ok(&[
        "link",
        "pr12",
        "assigned",
        "--space",
        &fixture.id("planning"),
    ]);

    let url = format!("{}/pulls/12", fixture.web);
    let found = fixture.ok(&["status", &url]);
    let found = found.as_array().unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    let space = fixture.id("planning");
    assert_eq!(found[0]["id"], space.as_str(), "{found:?}");
    assert_eq!(found[0]["relation"], "assigned", "{found:?}");
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn a_chats_watch_of_a_pr_the_forge_lacks_is_refused() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let (mut agent, _) = fixture.run_chat("planning", &[]);
    let space = fixture.id("planning");
    let refused = fixture.run(&["link", "pr13", "assigned", "--space", &space]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let chats = fixture.chats();
    assert_eq!(chats[0]["links"]["prs"], json!([]), "{chats}");
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn a_chats_watch_reports_the_failed_step_of_a_check() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let (mut agent, _) = fixture.run_chat("planning", &[]);
    let mut responses = failed_check_responses();
    responses["GET repos/team/project/pulls/8"]["body"] = json!({
        "number": 8, "title": "Fix crash", "state": "open",
        "head": {"sha": "head", "ref": "topic", "repo": {"full_name": "team/project"}},
        "base": {"ref": "main"}, "mergeable": true
    });
    responses["GET repos/team/project/commits/head/status?limit=50"] = json!({"body": {
        "total_count": 1, "statuses": [{"context": "rust", "status": "failure"}]
    }});
    responses["GET repos/team/project/issues/8/comments?limit=50&page=1"] = json!({"body": []});
    responses["GET repos/team/project/pulls/8/reviews?limit=50&page=1"] = json!({"body": []});
    fixture.respond(responses);
    let result = fixture.ok(&[
        "watch",
        "pr8",
        "--space",
        &fixture.id("planning"),
        "--timeout",
        "60",
    ]);
    let ci = (result["updates"].as_array().unwrap().iter())
        .find(|update| update["kind"] == "ci_completed")
        .unwrap_or_else(|| panic!("{result}"));
    let message = ci["message"].as_str().unwrap();
    assert!(message.contains("Main Test"), "{message}");
    fixture.ok(&[
        "link",
        "pr8",
        "assigned",
        "--space",
        &fixture.id("planning"),
    ]);
    let log = fixture.ok(&[
        "view",
        "pr",
        "--space",
        &fixture.id("planning"),
        "--check",
        "rust",
    ]);
    assert!(
        log["text"].as_str().unwrap().contains("assertion failed"),
        "{log}"
    );
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn github_views_and_watches_read_timed_out_jobs_but_not_commit_statuses() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let job = "https://github.com/team/project/actions/runs/12/job/34";
    let external = "https://ci.example/build/1";
    let mut open = pull(8, "open", "Fix", &[]);
    open["head"]["sha"] = json!("head");
    fixture.respond(json!({
        "GET repos/team/project/pulls/8": {"body": open},
        "GET repos/team/project/issues/8/comments?per_page=100&page=1": {"body": []},
        "GET repos/team/project/pulls/8/reviews?per_page=100&page=1": {"body": []},
        "GET repos/team/project/pulls/8/comments?per_page=100&page=1": {"body": []},
        "GET repos/team/project/commits/head/check-runs?filter=latest&per_page=100": {"body": {
            "total_count": 1, "check_runs": [
                {"name": "rust", "status": "completed", "conclusion": "timed_out", "details_url": job}
            ]}},
        "GET repos/team/project/commits/head/status?per_page=100": {"body": {
            "total_count": 1, "statuses": [
                {"context": "deploy", "state": "failure", "target_url": external}
            ]}},
        "GET repos/team/project/actions/jobs/34/logs": {"body": "assertion failed\n"},
    }));
    fixture.ok(&["link", "pr8", "assigned", "--space", &fixture.id("topic")]);
    let views = details(&fixture.ok(&[
        "view",
        "pr",
        "--no-comments",
        "--space",
        &fixture.id("topic"),
    ]));
    let logs = views[0]["check_logs"].as_array().unwrap();
    assert_eq!(logs.len(), 1, "{views}");
    assert_eq!(logs[0]["name"], "rust");
    assert_eq!(logs[0]["text"], "assertion failed\n");
    let result = fixture.ok(&[
        "watch",
        "pr",
        "--space",
        &fixture.id("topic"),
        "--timeout",
        "60",
    ]);
    let message = |name: &str| {
        result["updates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|update| update["check"]["name"] == name)
            .and_then(|update| update["message"].as_str())
            .unwrap_or_else(|| panic!("no update for {name}: {result}"))
            .to_owned()
    };
    let rust = message("rust");
    assert!(rust.starts_with("rust: timed_out"), "{rust}");
    assert_eq!(message("deploy"), "deploy: failure");
    let updates = result["updates"].as_array().unwrap().iter();
    let checks = updates.filter(|update| !support::fixture::is_assignment(update));
    assert_eq!(checks.count(), 2, "{result}");
}

#[test]
fn ci_actions_rerun_failed_jobs_and_cancel_running_runs_on_the_head() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let mut open = pull(8, "open", "Fix", &[]);
    open["head"]["sha"] = json!("head");
    let job = |run: u64, job: u64| {
        format!("https://github.com/team/project/actions/runs/{run}/job/{job}")
    };
    fixture.respond(json!({
        "GET repos/team/project/pulls/8": {"body": open},
        "GET repos/team/project/commits/head/check-runs?filter=latest&per_page=100": {"body": {
            "total_count": 5, "check_runs": [
                {"name": "rust", "status": "completed", "conclusion": "failure", "details_url": job(1, 11)},
                {"name": "coverage", "status": "completed", "conclusion": "failure", "details_url": "https://coverage.example/7"},
                {"name": "docs", "status": "completed", "conclusion": "cancelled", "details_url": job(1, 12)},
                {"name": "lint", "status": "in_progress", "conclusion": null, "details_url": job(2, 21)},
                {"name": "fmt", "status": "queued", "conclusion": null, "details_url": job(2, 22)}
            ]}},
        "GET repos/team/project/commits/head/status?per_page=100":
            {"body": {"total_count": 0, "statuses": []}},
        "POST repos/team/project/actions/runs/1/rerun-failed-jobs": {"status": 201},
        "POST repos/team/project/actions/jobs/11/rerun": {"status": 201},
        "POST repos/team/project/actions/runs/2/cancel": {"status": 202},
    }));
    let ci = |action: &str, checks: Value| {
        fixture.request(
            json!({"ci_action": {"space": {"space": fixture.id("topic")}, "item": "8",
            "action": action, "checks": checks}}),
        )
    };
    let posts = || {
        fixture
            .requests()
            .into_iter()
            .map(|request| request[0].as_str().unwrap().to_owned())
            .filter(|key| key.starts_with("POST"))
            .collect::<Vec<_>>()
    };
    let url = format!("{}/pull/8", fixture.web);

    let rerun = ci("rerun", json!([]));
    assert_eq!(rerun["type"], "ci_acted", "{rerun}");
    assert_eq!(
        rerun["data"],
        json!({"url": url, "action": "rerun", "checks": ["rust", "docs"]})
    );
    // Other providers' checks are left alone, and failed jobs of one run
    // rerun together, since rerunning one starts a new attempt of the run.
    assert_eq!(
        posts(),
        ["POST repos/team/project/actions/runs/1/rerun-failed-jobs"]
    );

    let cancel = ci("cancel", json!(["lint", "fmt"]));
    assert_eq!(cancel["data"]["checks"], json!(["lint", "fmt"]), "{cancel}");
    assert_eq!(posts(), ["POST repos/team/project/actions/runs/2/cancel"]);
    let event = fixture
        .events()
        .into_iter()
        .rfind(|event| event["kind"] == "item_changed")
        .unwrap();
    assert_eq!(
        event["item"],
        json!({"kind": "pr", "url": url, "action": "cancel"})
    );

    let refused = ci("rerun", json!(["lint"]));
    assert_eq!(refused["type"], "error", "{refused}");
    assert!(posts().is_empty());

    let rerun = fixture.ok(&[
        "ci",
        "rerun",
        "--pr",
        "8",
        "--check",
        "rust",
        "--space",
        &fixture.id("topic"),
    ]);
    assert_eq!(rerun["checks"], json!(["rust"]), "{rerun}");
    assert_eq!(posts(), ["POST repos/team/project/actions/jobs/11/rerun"]);

    let repository = fixture.space(&fixture.id("topic"))["repository_id"].clone();
    let in_checkout = |item: Value| {
        fixture.request(json!({"ci_action": {"checkout": repository, "item": item,
            "action": "rerun", "checks": ["rust"]}}))
    };
    let rerun = in_checkout(json!("8"));
    assert_eq!(rerun["data"]["checks"], json!(["rust"]), "{rerun}");
    assert_eq!(posts(), ["POST repos/team/project/actions/jobs/11/rerun"]);
    let refused = in_checkout(Value::Null);
    assert_eq!(refused["type"], "error", "{refused}");
}

#[test]
fn forgejo_ci_cancels_runs_and_reruns_jobs_from_release_17_as_the_scoped_agent() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let mut open = pull(8, "open", "Fix", &[]);
    open["head"]["sha"] = json!("head");
    let mut responses = json!({
        "GET repos/team/project/pulls/8": {"body": open},
        "GET repos/team/project/commits/head/status?limit=50": {"body": {"total_count": 3, "statuses": [
            {"context": "rust", "status": "pending", "target_url": "/team/project/actions/runs/2765/jobs/1"},
            {"context": "docs", "status": "pending", "target_url": "/team/project/actions/runs/2765/jobs/0"},
            {"context": "lint", "status": "failure", "target_url": "/team/project/actions/runs/2764/jobs/0"}
        ]}},
        "GET repos/team/project/actions/runs?run_number=2765": {"body": {"workflow_runs": [
            {"id": 9331, "index_in_repo": 2765, "commit_sha": "old", "status": "running"}
        ]}},
        "POST repos/team/project/actions/runs/9331/cancel": {"status": 204},
        "GET repos/team/project/actions/runs/9331/jobs": {"body": [
            {"id": 18344, "name": "rust", "run_id": 9331, "status": "cancelled"}
        ]},
    });
    fixture.respond(responses.clone());
    let exported = fixture.ok(&["internal", "env", &fixture.id("topic")]);
    let scope = exported["SHOAL_SCOPE_TOKEN"].as_str().unwrap();
    let ci = |action: &str| {
        fixture.request_as(
            json!({"ci_action": {"space": {"space": fixture.id("topic")}, "item": "8", "action": action,
                "checks": []}}),
            Some(scope),
        )
    };
    let cancel = ci("cancel");
    assert_eq!(
        cancel["data"]["checks"],
        json!(["rust", "docs"]),
        "{cancel}"
    );
    let posts = fixture
        .requests()
        .into_iter()
        .filter(|request| request[0].as_str().unwrap().starts_with("POST"))
        .collect::<Vec<_>>();
    assert_eq!(
        posts,
        [json!([
            "POST repos/team/project/actions/runs/9331/cancel",
            null,
            "token usertoken"
        ])]
    );

    // The fixture's server runs Forgejo 11, which cannot rerun.
    let rerun = ci("rerun");
    assert_eq!(rerun["type"], "error", "{rerun}");
    assert!(fixture.requests().is_empty());

    // Forgejo 17 reruns the failed check's job by its index in the run.
    let more = json!({
        "GET version": {"body": {"version": "17.0.1+gitea-1.22.0"}},
        "GET repos/team/project/actions/runs?run_number=2764": {"body": {"workflow_runs": [
            {"id": 9330, "index_in_repo": 2764, "commit_sha": "head", "status": "failure"}
        ]}},
        "GET repos/team/project/actions/runs/9330/jobs": [
            {"body": [{"id": 18340, "name": "lint", "run_id": 9330, "status": "failure",
                "attempt": 1}]},
            {"body": [{"id": 18340, "name": "lint", "run_id": 9330, "status": "waiting",
                "attempt": 2}]}
        ],
        "POST repos/team/project/actions/jobs/18340/rerun": {"status": 204},
    });
    responses
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    fixture.respond(responses);
    let rerun = ci("rerun");
    assert_eq!(rerun["data"]["checks"], json!(["lint"]), "{rerun}");
    assert_eq!(
        writes(&fixture),
        [json!([
            "POST repos/team/project/actions/jobs/18340/rerun",
            null
        ])]
    );
}

#[test]
fn ci_runs_start_on_the_workspace_branch_with_inputs() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let dispatch = "POST repos/team/project/actions/workflows/deps.yml/dispatches";
    fixture.respond(json!({dispatch: {"status": 204}}));
    let started = fixture.ok(&[
        "ci",
        "run",
        "deps.yml",
        "--space",
        &fixture.id("topic"),
        "--input",
        "level=full",
        "--input",
        "note=a=b",
    ]);
    assert_eq!(
        started,
        json!({"workflow": "deps.yml", "branch": "topic"}),
        "{started}"
    );
    assert_eq!(
        writes(&fixture),
        [json!([dispatch, {"ref": "topic", "inputs": {"level": "full", "note": "a=b"}}])]
    );

    let exported = fixture.ok(&["internal", "env", &fixture.id("topic")]);
    let scope = exported["SHOAL_SCOPE_TOKEN"].as_str().unwrap();
    let start = |branch: &str| {
        fixture.request_as(
            json!({"start_ci_run": {"space": {"space": fixture.id("topic")}, "workflow": "deps.yml",
                "branch": branch, "inputs": {}}}),
            Some(scope),
        )
    };
    let refused = start("elsewhere");
    assert_eq!(refused["type"], "error", "{refused}");
    assert!(fixture.requests().is_empty());
    for branch in ["topic", "main"] {
        let started = start(branch);
        assert_eq!(started["type"], "ci_run_started", "{started}");
        assert_eq!(
            writes(&fixture),
            [json!([dispatch, {"ref": branch, "inputs": {}}])]
        );
    }
    let unscoped = fixture.request(
        json!({"start_ci_run": {"space": {"space": fixture.id("topic")},
        "workflow": "deps.yml", "branch": "main", "inputs": {}}}),
    );
    assert_eq!(unscoped["data"]["branch"], "main", "{unscoped}");

    for (args, error) in [
        (&["--branch", " "], "branch must be nonempty"),
        (&["--input", " =x"], "expected NAME=VALUE"),
    ] {
        let output = fixture.run(&[&["ci", "run", "deps.yml"][..], args].concat());
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(error),
            "{}",
            printed(&output)
        );
    }
}

#[test]
fn workflow_links_start_runs_in_their_repository_on_their_branch() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let own = "POST repos/team/project/actions/workflows/deps.yml/dispatches";
    let other = "POST repos/other/tool/actions/workflows/ci.yml/dispatches";
    fixture.respond(json!({
        own: {"status": 204},
        other: {"status": 204},
        "GET repos/other/tool": {"body": {"full_name": "other/tool", "default_branch": "trunk"}},
    }));
    let page = "https://github.com/team/project/actions/workflows/deps.yml";
    let started = fixture.ok(&["ci", "run", page, "--space", &fixture.id("topic")]);
    assert_eq!(
        started,
        json!({"workflow": "deps.yml", "branch": "topic"}),
        "{started}"
    );
    let file = "https://github.com/team/project/blob/release/1/.github/workflows/deps.yml";
    let started = fixture.ok(&["ci", "run", file, "--space", &fixture.id("topic")]);
    assert_eq!(started["branch"], "release/1", "{started}");
    assert_eq!(
        writes(&fixture),
        [
            json!([own, {"ref": "topic", "inputs": {}}]),
            json!([own, {"ref": "release/1", "inputs": {}}])
        ]
    );
    let started = fixture.ok(&[
        "ci",
        "run",
        "https://github.com/other/tool/actions/workflows/ci.yml",
    ]);
    assert_eq!(
        started,
        json!({"workflow": "ci.yml", "branch": "trunk"}),
        "{started}"
    );
    assert_eq!(
        writes(&fixture),
        [json!([other, {"ref": "trunk", "inputs": {}}])]
    );
    let output = fixture.run(&[
        "ci",
        "run",
        "https://github.com/other/tool/actions/workflows/ci.yml",
        "--space",
        &fixture.id("topic"),
    ]);
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains("find it in the forge's web UI and follow it with shoal link <URL> opened"),
        "{}",
        printed(&output)
    );
    let output = fixture.run(&["ci", "run", "https://github.com/team/project/pull/8"]);
    assert!(!output.status.success(), "{}", printed(&output));
}

#[test]
fn forgejo_workflow_links_of_another_repository_link_the_run_for_the_user_only() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let dispatch = "POST repos/other/project/actions/workflows/deps.yml/dispatches";
    fixture.respond(json!({
        "GET repos/other/project": {"body": {"default_branch": "main"}},
        dispatch: {"status": 201, "body": {"id": 50, "run_number": 5}},
    }));
    let other = fixture.web.replace("/team/project", "/other/project");
    let page = format!("{other}/actions?workflow=deps.yml");
    let started = fixture.ok(&["ci", "run", &page, "--space", &fixture.id("topic")]);
    assert_eq!(
        (&started["branch"], &started["url"], &started["linked"]),
        (
            &json!("main"),
            &json!(format!("{other}/actions/runs/5")),
            &json!(true)
        ),
        "{started}"
    );
    let links = &fixture.space(&fixture.id("topic"))["links"];
    assert_eq!(links["opened"][0]["url"], started["url"], "{links}");
    assert_eq!(
        writes(&fixture),
        [json!([dispatch, {"ref": "main", "inputs": {}, "return_run_info": true}])]
    );

    let exported = fixture.ok(&["internal", "env", &fixture.id("topic")]);
    let scope = exported["SHOAL_SCOPE_TOKEN"].as_str().unwrap();
    let own_file = format!(
        "{}/src/branch/elsewhere/.forgejo/workflows/deps.yml",
        fixture.web
    );
    for (workflow, error) in [
        (page.as_str(), "own repository"),
        (own_file.as_str(), "this space's scope"),
    ] {
        let refused = fixture.request_as(
            json!({"start_ci_run": {"workflow": workflow, "branch": null, "inputs": {}}}),
            Some(scope),
        );
        assert!(
            refused["data"]["message"]
                .as_str()
                .unwrap_or_default()
                .contains(error),
            "{workflow}: {refused}"
        );
    }
    assert!(writes(&fixture).is_empty());
}

#[test]
fn ci_runs_are_started_viewed_and_listed_from_a_registered_checkout() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let dispatch = "POST repos/team/project/actions/workflows/deps.yml/dispatches";
    let run = json!({"id": 9331, "index_in_repo": 2765, "prettyref": "main",
        "workflow_id": "deps.yml", "status": "success"});
    fixture.respond(json!({
        "GET repos/team/project": {"body": {"default_branch": "main"}},
        dispatch: {"status": 201, "body": {"id": 9331, "run_number": 2765}},
        "GET repos/team/project/actions/runs?run_number=2765": {"body": {"workflow_runs": [run]}},
        "GET repos/team/project/actions/runs/9331/jobs": {"body": [
            {"id": 18344, "name": "build", "run_id": 9331, "status": "success"}
        ]},
        "GET repos/team/project/actions/runs?limit=10&page=1&ref=refs%2Fheads%2Fmain":
            {"body": {"workflow_runs": [run], "total_count": 1}},
    }));
    let in_checkout = |args: &[&str]| {
        let output = (fixture.command().current_dir(&fixture.repo))
            .arg("--json")
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {}", printed(&output));
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let url = format!("{}/actions/runs/2765", fixture.web);

    let started = in_checkout(&["ci", "run", "deps.yml"]);
    assert_eq!(
        started,
        json!({"workflow": "deps.yml", "branch": "main", "url": url}),
        "{started}"
    );
    assert_eq!(
        writes(&fixture),
        [json!([dispatch, {"ref": "main", "inputs": {}, "return_run_info": true}])]
    );
    let view = details(&in_checkout(&["view", "ci2765"]))[0].clone();
    assert_eq!(
        (&view["url"], &view["state"]),
        (&json!(url), &json!("finished"))
    );
    let runs = in_checkout(&["ci", "ls"]);
    assert_eq!(runs[0]["url"], url, "{runs}");
    let repo = fixture.repo.to_str().unwrap();
    let runs = fixture.ok(&["ci", "ls", "--repo", repo]);
    assert_eq!(runs[0]["url"], url, "{runs}");
    let view = details(&fixture.ok(&["view", "ci2765", "--repo", repo]))[0].clone();
    assert_eq!(view["url"], url, "{view}");
}

#[test]
fn a_chat_runs_ci_on_the_default_branch_and_acts_on_its_linked_prs_runs() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let (mut agent, _) = fixture.run_chat("planning", &[]);
    let mut open = pull(8, "open", "Fix", &[]);
    open["head"]["sha"] = json!("head");
    let run = json!({"id": 9331, "index_in_repo": 2765, "prettyref": "topic",
        "workflow_id": "deps.yml", "status": "running", "commit_sha": "head"});
    let dispatch = "POST repos/team/project/actions/workflows/deps.yml/dispatches";
    fixture.respond(json!({
        "GET repos/team/project": {"body": {"default_branch": "main"}},
        "GET repos/team/project/pulls/8": {"body": open},
        "GET repos/team/project/actions/runs?limit=10&page=1&ref=refs%2Fheads%2Fmain":
            {"body": {"workflow_runs": [], "total_count": 0}},
        "GET repos/team/project/actions/runs?limit=10&page=1&head_sha=head":
            {"body": {"workflow_runs": [run], "total_count": 1}},
        "GET repos/team/project/commits/head/status?limit=50": {"body": {"total_count": 1, "statuses": [
            {"context": "rust", "status": "pending", "target_url": "/team/project/actions/runs/2765/jobs/0"}
        ]}},
        "GET repos/team/project/actions/runs?run_number=2765": {"body": {"workflow_runs": [run]}},
        "POST repos/team/project/actions/runs/9331/cancel": {"status": 204},
        "GET repos/team/project/actions/runs/9331/jobs": {"body": [
            {"id": 18344, "name": "rust", "run_id": 9331, "status": "cancelled"}
        ]},
        dispatch: {"status": 201, "body": {"id": 9332, "run_number": 2766}},
    }));

    assert_eq!(
        fixture.ok(&["ci", "ls", "--space", &fixture.id("planning")]),
        json!([])
    );
    let started = fixture.ok(&["ci", "run", "deps.yml", "--space", &fixture.id("planning")]);
    assert_eq!(
        (&started["branch"], &started["linked"]),
        (&json!("main"), &json!(true)),
        "{started}"
    );
    assert_eq!(
        writes(&fixture),
        [json!([dispatch, {"ref": "main", "inputs": {}, "return_run_info": true}])]
    );
    let chats = fixture.chats();
    let opened = &chats[0]["links"]["opened"];
    assert_eq!(opened[0]["url"], started["url"], "{chats}");

    fixture.ok(&[
        "link",
        "pr8",
        "assigned",
        "--space",
        &fixture.id("planning"),
    ]);
    let runs = fixture.ok(&["ci", "ls", "--space", &fixture.id("planning")]);
    let url = format!("{}/actions/runs/2765", fixture.web);
    assert_eq!(runs[0]["url"], url, "{runs}");
    let cancelled = fixture.ok(&["ci", "cancel", "--space", &fixture.id("planning")]);
    assert_eq!(cancelled["checks"], json!(["rust"]), "{cancelled}");
    assert_eq!(
        writes(&fixture),
        [json!([
            "POST repos/team/project/actions/runs/9331/cancel",
            null
        ])]
    );
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn forgejo_ci_runs_link_the_run_they_start() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let dispatch = "POST repos/team/project/actions/workflows/deps.yml/dispatches";
    fixture.respond(json!({
        dispatch: {"status": 201, "body": {"id": 9331, "run_number": 2765, "jobs": ["audit"]}},
    }));
    let started = fixture.ok(&["ci", "run", "deps.yml", "--space", &fixture.id("topic")]);
    assert_eq!(
        started["url"],
        format!("{}/actions/runs/2765", fixture.web),
        "{started}"
    );
    assert_eq!(
        writes(&fixture),
        [json!([dispatch, {"ref": "topic", "inputs": {}, "return_run_info": true}])]
    );
    assert_eq!(started["linked"], true, "{started}");
    let links = &fixture.space(&fixture.id("topic"))["links"];
    assert_eq!(
        links["opened"],
        json!([{"kind": "ci", "url": started["url"], "title": "deps.yml"}]),
        "{links}"
    );
    let output = fixture.run(&["ci", "run", "--space", &fixture.id("topic")]);
    assert!(!output.status.success(), "{}", printed(&output));
}

#[test]
fn linked_runs_are_viewed_and_watched_for_each_finish() {
    let fixture = Fixture::new(Forge::Forgejo, "[cleanup.auto]\nenabled=false\n");
    let respond_at = |status: &str, stopped: &str| {
        fixture.respond(json!({
            "GET repos/team/project/actions/runs?run_number=2765": {"body": {"workflow_runs": [
                {"id": 9331, "index_in_repo": 2765, "prettyref": "main",
                    "workflow_id": "flaky.yml", "status": status, "stopped": stopped}
            ]}},
            "GET repos/team/project/actions/runs/9331/jobs": {"body": [
                {"id": 18345, "name": "test", "run_id": 9331, "status": status}
            ]},
            "GET repos/team/project/actions/jobs/18345/logs":
                {"body": "⭐ Run Tests\nboom\n⚙️ [runner]: exitcode '1': failure\n"},
        }))
    };
    let respond = |status: &str| respond_at(status, "2026-11-21T23:08:00+01:00");
    respond("running");
    let url = format!("{}/actions/runs/2765", fixture.web);
    let output = fixture.run(&[
        "link",
        "ci2765",
        "assigned",
        "--space",
        &fixture.id("topic"),
    ]);
    assert!(!output.status.success(), "{}", printed(&output));
    let job = format!("{url}/jobs/0");
    fixture.ok(&["link", &job, "related", "--space", &fixture.id("topic")]);
    let viewed = details(&fixture.ok(&["view", "--space", &fixture.id("topic")]));
    assert_eq!(
        (&viewed[0]["kind"], &viewed[0]["url"], &viewed[0]["state"]),
        (&json!("ci"), &json!(url), &json!("running")),
        "{viewed}"
    );
    let running = fixture.ok(&[
        "watch",
        "ci",
        "--space",
        &fixture.id("topic"),
        "--timeout",
        "1",
    ]);
    assert_eq!(running["updates"], json!([]), "{running}");
    respond("failure");
    let finished = fixture.ok(&[
        "watch",
        "ci",
        "--space",
        &fixture.id("topic"),
        "--timeout",
        "600",
    ]);
    let update = &finished["updates"][0];
    assert_eq!(
        (&update["url"], &update["kind"]),
        (&json!(url), &json!("ci_completed")),
        "{finished}"
    );
    let message = update["message"].as_str().unwrap_or_default();
    assert!(message.contains("Tests"), "{finished}");
    let rerun = fixture.ok(&[
        "watch",
        "ci",
        "--space",
        &fixture.id("topic"),
        "--timeout",
        "1",
    ]);
    assert_eq!(rerun["updates"], json!([]), "{rerun}");
    respond_at("failure", "2026-11-21T23:28:04+01:00");
    let rerun = fixture.ok(&[
        "watch",
        "ci",
        "--space",
        &fixture.id("topic"),
        "--timeout",
        "600",
    ]);
    assert_eq!(
        (&rerun["updates"][0]["url"], &rerun["updates"][0]["kind"]),
        (&json!(url), &json!("ci_completed")),
        "{rerun}"
    );
    let viewed = details(&fixture.ok(&["view", "ci", "--space", &fixture.id("topic")]));
    assert_eq!(viewed[0]["state"], "failed", "{viewed}");
    let output = fixture.run(&["ready", "ci", "--space", &fixture.id("topic")]);
    assert!(!output.status.success(), "{}", printed(&output));
    fixture.ok(&[
        "unlink",
        "ci2765",
        "related",
        "--space",
        &fixture.id("topic"),
    ]);
    let links = &fixture.space(&fixture.id("topic"))["links"];
    assert_eq!(links["related"], json!([]), "{links}");
    fixture.ok(&["link", "ci2765", "opened", "--space", &fixture.id("topic")]);
    let again = fixture.ok(&[
        "watch",
        "ci",
        "--space",
        &fixture.id("topic"),
        "--timeout",
        "600",
    ]);
    assert_eq!(again["updates"][0]["kind"], "ci_completed", "{again}");
}

#[test]
fn a_chat_links_views_and_watches_items_as_a_workspace_does() {
    let fixture = Fixture::new(Forge::Forgejo, "[cleanup.auto]\nenabled=false\n");
    let (mut agent, _) = fixture.run_chat("planning", &[]);
    let respond = |status: &str| {
        fixture.respond(json!({
            "GET repos/team/project/actions/runs?run_number=2765": {"body": {"workflow_runs": [
                {"id": 9331, "index_in_repo": 2765, "prettyref": "main",
                    "workflow_id": "flaky.yml", "status": status}
            ]}},
            "GET repos/team/project/actions/runs/9331/jobs": {"body": [
                {"id": 18345, "name": "test", "run_id": 9331, "status": status}
            ]},
            "GET repos/team/project/actions/jobs/18345/logs":
                {"body": "⭐ Run Tests\nboom\n⚙️ [runner]: exitcode '1': failure\n"},
            "GET repos/team/project/pulls/9": {"body": pull(9, "open", "Fix", &[])},
        }))
    };
    respond("running");
    let run = format!("{}/actions/runs/2765", fixture.web);
    let pr = format!("{}/pulls/9", fixture.web);
    fixture.ok(&[
        "link",
        "ci2765",
        "related",
        "--space",
        &fixture.id("planning"),
    ]);
    fixture.ok(&[
        "link",
        "pr9",
        "assigned",
        "--space",
        &fixture.id("planning"),
    ]);
    let selected = fixture.request(
        json!({"select_items": {"space": {"space": fixture.id("planning")},
        "selection": {"kind": null, "input": null}}}),
    );
    let urls: Vec<&Value> = selected["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| &item["url"])
        .collect();
    assert_eq!(urls, [&json!(pr), &json!(run)], "{selected}");
    let chats = fixture.chats();
    let links = &chats[0]["links"];
    assert_eq!(
        links["prs"],
        json!([{"kind": "pr", "title": "Fix", "url": pr}]),
        "{chats}"
    );
    assert_eq!(links["related"][0]["url"], json!(run), "{chats}");
    let viewed = details(&fixture.ok(&["view", "ci", "--space", &fixture.id("planning")]));
    assert_eq!(viewed[0]["state"], "running", "{viewed}");

    let running = fixture.ok(&[
        "watch",
        "ci",
        "--space",
        &fixture.id("planning"),
        "--timeout",
        "1",
    ]);
    assert_eq!(running["updates"], json!([]), "{running}");
    respond("failure");
    let finished = fixture.ok(&[
        "watch",
        "ci",
        "--space",
        &fixture.id("planning"),
        "--timeout",
        "600",
    ]);
    assert_eq!(finished["updates"][0]["kind"], "ci_completed", "{finished}");
    fixture.ok(&[
        "unlink",
        "pr9",
        "assigned",
        "--space",
        &fixture.id("planning"),
    ]);
    fixture.ok(&[
        "unlink",
        "ci2765",
        "related",
        "--space",
        &fixture.id("planning"),
    ]);
    fixture.ok(&[
        "link",
        "pr11",
        "related",
        "--space",
        &fixture.id("planning"),
    ]);
    fixture.requests();
    fixture.ok(&[
        "unlink",
        "pr11",
        "related",
        "--space",
        &fixture.id("planning"),
    ]);
    assert_eq!(fixture.requests(), Vec::<Value>::new());
    let selected = fixture.request(
        json!({"select_items": {"space": {"space": fixture.id("planning")},
        "selection": {"kind": null, "input": null}}}),
    );
    assert_eq!(selected["data"]["items"], json!([]), "{selected}");
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn github_reports_runs_waiting_for_approval_and_approves_them_as_the_user() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let mut open = pull(8, "open", "Fix", &[]);
    open["head"]["sha"] = json!("head");
    let run = |id: u64, conclusion: &str| {
        json!({"id": id, "head_branch": "contributor", "status": "completed",
            "conclusion": conclusion, "path": ".github/workflows/ci.yml",
            "html_url": format!("https://github.com/team/project/actions/runs/{id}")})
    };
    let url = |id: u64| format!("https://github.com/team/project/actions/runs/{id}");
    fixture.respond(json!({
        "GET repos/team/project/pulls/8/comments?per_page=100&page=1": {"body": []},
        "GET repos/team/project/pulls/8": {"body": open},
        "GET repos/team/project/actions/runs?head_sha=head&status=action_required&per_page=50&page=1":
            {"body": {"total_count": 1, "workflow_runs": [run(21, "action_required")]}},
        "GET repos/team/project/actions/runs/21": {"body": run(21, "action_required")},
        "GET repos/team/project/actions/runs/22": {"body": run(22, "success")},
        "POST repos/team/project/actions/runs/21/approve": {"status": 201},
    }));
    let waiting = json!([{"url": url(21), "workflow": "ci.yml"}]);
    let view = &details(&fixture.ok(&[
        "view",
        "pr8",
        "--no-comments",
        "--space",
        &fixture.id("topic"),
    ]))[0];
    assert_eq!(view["pr"]["checks"], json!([]), "{view}");
    assert_eq!(view["pr"]["waiting_runs"], waiting, "{view}");
    fixture.ok(&["link", "pr8", "assigned", "--space", &fixture.id("topic")]);
    fixture.requests();

    let shoal = support::shoal_binary();
    let scoped = |approve: &[&str]| {
        fixture.run(
            &[
                &["run", "--workspace", &fixture.id("topic"), "--", shoal][..],
                approve,
            ]
            .concat(),
        )
    };
    let proposed = scoped(&["ci", "approve", "--pr", "8"]);
    assert_eq!(proposed.status.code(), Some(2), "{}", printed(&proposed));
    let refused = scoped(&["ci", "approve", &url(22)]);
    assert_eq!(refused.status.code(), Some(1), "{}", printed(&refused));
    let requests = fixture.requests();
    assert!(
        (requests.iter()).all(|request| request[0]
            .as_str()
            .is_some_and(|line| line.starts_with("GET "))),
        "{requests:?}"
    );

    let approved = fixture.ok(&["ci", "approve", "--space", &fixture.id("topic")]);
    assert_eq!(approved, json!({"approved": [url(21)]}));
    let posts = fixture
        .requests()
        .into_iter()
        .filter(|request| request[0].as_str().unwrap().starts_with("POST"))
        .collect::<Vec<_>>();
    assert_eq!(
        posts,
        [json!([
            "POST repos/team/project/actions/runs/21/approve",
            null,
            "Bearer usertoken"
        ])]
    );
    let output = fixture.run(&["ci", "approve", "22", "--space", &fixture.id("topic")]);
    assert!(!output.status.success(), "{}", printed(&output));
    assert!(writes(&fixture).is_empty());
}

#[test]
fn a_watched_run_waiting_for_approval_reports_once_it_has_run() {
    let fixture = Fixture::new(Forge::GitHub, "[cleanup.auto]\nenabled=false\n");
    let url = "https://github.com/team/project/actions/runs/21";
    let respond = |conclusion: &str| {
        fixture.respond(json!({
            "GET repos/team/project/actions/runs/21": {"body": {"id": 21,
                "head_branch": "contributor", "status": "completed", "conclusion": conclusion,
                "html_url": url}},
        }))
    };
    // GitHub reports a held run as completed, but it has yet to run.
    respond("action_required");
    fixture.ok(&["link", url, "related", "--space", &fixture.id("topic")]);
    let held = fixture.ok(&[
        "watch",
        "ci",
        "--space",
        &fixture.id("topic"),
        "--timeout",
        "1",
    ]);
    assert_eq!(held["updates"], json!([]), "{held}");
    respond("success");
    let finished = fixture.ok(&[
        "watch",
        "ci",
        "--space",
        &fixture.id("topic"),
        "--timeout",
        "600",
    ]);
    assert_eq!(finished["updates"][0]["kind"], "ci_completed", "{finished}");
}

#[test]
fn forgejo_lists_runs_waiting_for_approval_but_leaves_approving_to_its_web_ui() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let mut open = pull(8, "open", "Fix", &[]);
    open["head"]["sha"] = json!("head");
    let run = |number: u64, need_approval: bool| {
        json!({"id": 9330 + number, "index_in_repo": number, "prettyref": "contributor",
            "workflow_id": "ci.yml", "status": "blocked", "need_approval": need_approval})
    };
    fixture.respond(json!({
        "GET repos/team/project/pulls/8": {"body": open},
        "GET repos/team/project/commits/head/status?limit=50": {"body": {"total_count": 0, "statuses": []}},
        "GET repos/team/project/pulls/8/reviews?limit=50&page=1": {"body": []},
        "GET repos/team/project/issues/8/timeline?limit=50&page=1": {"body": []},
        "GET repos/team/project/actions/runs?limit=50&page=1&head_sha=head": {"body": {
            "workflow_runs": (2700..2750).map(|number| run(number, false)).collect::<Vec<_>>(),
            "total_count": 51}},
        "GET repos/team/project/actions/runs?limit=50&page=2&head_sha=head":
            {"body": {"workflow_runs": [run(2766, true)], "total_count": 51}},
    }));
    let view = &details(&fixture.ok(&[
        "view",
        "pr8",
        "--no-comments",
        "--space",
        &fixture.id("topic"),
    ]))[0];
    assert_eq!(
        view["pr"]["waiting_runs"],
        json!([{"url": format!("{}/actions/runs/2766", fixture.web), "workflow": "ci.yml"}]),
        "{view}"
    );
    fixture.requests();
    let output = fixture.run(&[
        "ci",
        "approve",
        "--pr",
        "8",
        "--space",
        &fixture.id("topic"),
    ]);
    assert!(!output.status.success(), "{}", printed(&output));
    assert!(fixture.requests().is_empty());
}

#[test]
fn ci_run_actions_rerun_and_cancel_runs_of_the_workspace_branch() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let run = |id: u64, branch: &str| {
        json!({"body": {"id": id, "head_branch": branch, "status": "completed",
            "conclusion": "failure",
            "html_url": format!("https://github.com/team/project/actions/runs/{id}")}})
    };
    fixture.respond(json!({
        "GET repos/team/project/actions/runs/12": run(12, "topic"),
        "GET repos/team/project/actions/runs/13": run(13, "elsewhere"),
        "POST repos/team/project/actions/runs/12/rerun-failed-jobs": {"status": 201},
        "POST repos/team/project/actions/runs/12/cancel": {"status": 202},
        "POST repos/team/project/actions/runs/13/rerun": {"status": 201},
    }));
    let url = "https://github.com/team/project/actions/runs/12";
    let rerun = fixture.ok(&[
        "ci",
        "rerun",
        &format!("{url}/job/34"),
        "--failed",
        "--space",
        &fixture.id("topic"),
    ]);
    assert_eq!(rerun, json!({"url": url, "action": "rerun", "jobs": []}));
    assert_eq!(
        writes(&fixture),
        [json!([
            "POST repos/team/project/actions/runs/12/rerun-failed-jobs",
            null
        ])]
    );

    let exported = fixture.ok(&["internal", "env", &fixture.id("topic")]);
    let scope = exported["SHOAL_SCOPE_TOKEN"].as_str().unwrap();
    let act = |run: &str, action: &str, scope| {
        fixture.request_as(
            json!({"ci_run_action": {"space": {"space": fixture.id("topic")}, "run": run, "action": action,
                "failed": false}}),
            scope,
        )
    };
    let cancel = act("12", "cancel", Some(scope));
    assert_eq!(cancel["type"], "ci_run_acted", "{cancel}");
    assert_eq!(
        writes(&fixture),
        [json!([
            "POST repos/team/project/actions/runs/12/cancel",
            null
        ])]
    );
    let refused = act("13", "rerun", Some(scope));
    assert_eq!(refused["type"], "error", "{refused}");
    assert!(writes(&fixture).is_empty());
    let unscoped = act("13", "rerun", None);
    assert_eq!(unscoped["type"], "ci_run_acted", "{unscoped}");
    assert_eq!(
        writes(&fixture),
        [json!([
            "POST repos/team/project/actions/runs/13/rerun",
            null
        ])]
    );

    let other = act(
        "https://github.com/other/project/actions/runs/12",
        "cancel",
        Some(scope),
    );
    assert_eq!(other["type"], "error", "{other}");
    assert!(fixture.requests().is_empty());
    let output = fixture.run(&["ci", "cancel", "ci.yml"]);
    assert!(!output.status.success(), "{}", printed(&output));
}

#[test]
fn runs_of_another_repository_are_read_linked_and_acted_on_by_the_user() {
    let fixture = Fixture::new(Forge::Forgejo, "[cleanup.auto]\nenabled=false\n");
    fixture.respond(json!({
        "GET repos/other/project/actions/runs?run_number=7": {"body": {"workflow_runs": [
            {"id": 70, "index_in_repo": 7, "prettyref": "main", "workflow_id": "deps.yml",
                "status": "failure"}
        ]}},
        "GET repos/other/project/actions/runs/70/jobs": {"body": [
            {"id": 701, "name": "audit", "run_id": 70, "status": "failure"}
        ]},
        "GET repos/other/project/actions/jobs/701/logs": {"body": "advisory found\n"},
        "POST repos/other/project/actions/runs/70/cancel": {"status": 204},
        "GET repos/other/project": {"body": {"default_branch": "main"}},
        "GET repos/other/project/actions/runs?limit=10&page=1&ref=refs%2Fheads%2Fmain":
            {"body": {"workflow_runs": [{"id": 70, "index_in_repo": 7, "prettyref": "main",
                "workflow_id": "deps.yml", "status": "failure"}], "total_count": 1}},
    }));
    let other = format!(
        "{}/actions/runs/7",
        fixture.web.replace("/team/project", "/other/project")
    );

    let view = details(&fixture.ok(&["view", &other]))[0].clone();
    assert_eq!(
        (&view["url"], &view["branch"]),
        (&json!(other), &json!("main"))
    );
    assert_eq!(view["logs"][0]["text"], "advisory found\n", "{view}");
    let repository = fixture.web.replace("/team/project", "/other/project");
    let runs = fixture.ok(&["ci", "ls", "--repo", &repository]);
    assert_eq!(runs[0]["url"], other, "{runs}");
    let workflow = format!("{repository}/actions?workflow=deps.yml");
    let output = fixture.run(&["ci", "run", &workflow, "--repo", &fixture.web]);
    assert!(!output.status.success(), "{}", printed(&output));
    assert!(writes(&fixture).is_empty());
    let cancelled = fixture.ok(&["ci", "cancel", &other]);
    assert_eq!(cancelled["url"], other, "{cancelled}");
    assert_eq!(
        writes(&fixture),
        [json!([
            "POST repos/other/project/actions/runs/70/cancel",
            null
        ])]
    );

    let viewed =
        details(&fixture.ok(&["view", &other, "--space", &fixture.id("topic")]))[0].clone();
    assert_eq!(viewed["url"], other, "{viewed}");
    fixture.ok(&["link", &other, "related", "--space", &fixture.id("topic")]);
    let links = &fixture.space(&fixture.id("topic"))["links"];
    assert_eq!(
        links["related"],
        json!([{"kind": "ci", "url": other, "title": "deps.yml"}]),
        "{links}"
    );
    let watched = fixture.ok(&[
        "watch",
        &other,
        "--space",
        &fixture.id("topic"),
        "--timeout",
        "600",
    ]);
    let update = &watched["updates"][0];
    assert_eq!(
        (&update["url"], &update["kind"]),
        (&json!(other), &json!("ci_completed")),
        "{watched}"
    );
    fixture.ok(&["unlink", &other, "related", "--space", &fixture.id("topic")]);

    let exported = fixture.ok(&["internal", "env", &fixture.id("topic")]);
    let scope = exported["SHOAL_SCOPE_TOKEN"].as_str().unwrap();
    for method in [
        json!({"view_ci_run": {"run": other}}),
        json!({"ci_run_jobs": {"space": {"space": fixture.id("topic")}, "run": other}}),
        json!({"list_ci_runs": {"repository": repository, "filter": {"branch": null,
            "workflow": null, "limit": 10}}}),
    ] {
        let read = fixture.request_as(method.clone(), Some(scope));
        assert_ne!(read["type"], "error", "{method}: {read}");
    }
    for method in [
        json!({"ci_run_action": {"run": other, "action": "cancel", "failed": false}}),
        json!({"link_item": {"space": fixture.id("topic"), "kind": "ci", "item": other,
            "relation": "related"}}),
        json!({"watch_items": {"space": fixture.id("topic"), "selection": {"kind": "ci",
            "input": other}, "timeout_secs": 1}}),
    ] {
        let refused = fixture.request_as(method.clone(), Some(scope));
        assert!(
            refused["data"]["message"]
                .as_str()
                .unwrap_or_default()
                .contains("own repository"),
            "{method}: {refused}"
        );
    }
    assert!(writes(&fixture).is_empty());
}

#[test]
fn forgejo_ci_run_actions_cancel_by_run_number_and_rerun_from_release_17() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let run = json!({"workflow_runs": [
        {"id": 9331, "index_in_repo": 2765, "prettyref": "topic", "status": "running"}
    ]});
    fixture.respond(json!({
        "GET repos/team/project/actions/runs?run_number=2765": {"body": run},
        "POST repos/team/project/actions/runs/9331/cancel": {"status": 204},
        "GET repos/team/project/actions/runs/9331/jobs": {"body": [
            {"id": 18344, "name": "rust", "run_id": 9331, "status": "cancelled"}
        ]},
    }));
    let url = format!("{}/actions/runs/2765", fixture.web);
    let cancel = fixture.ok(&["ci", "cancel", &url, "--space", &fixture.id("topic")]);
    assert_eq!(cancel["url"], url, "{cancel}");
    assert_eq!(
        writes(&fixture),
        [json!([
            "POST repos/team/project/actions/runs/9331/cancel",
            null
        ])]
    );
    // The fixture's server runs Forgejo 11, which cannot rerun.
    let output = fixture.run(&["ci", "rerun", "2765", "--space", &fixture.id("topic")]);
    assert!(!output.status.success(), "{}", printed(&output));
    assert!(fixture.requests().is_empty());

    fixture.respond(json!({
        "GET version": {"body": {"version": "17.0.1+gitea-1.22.0"}},
        "GET repos/team/project/actions/runs?run_number=2765": {"body": run},
        "GET repos/team/project/actions/runs/9331/jobs": {"body": [
            {"id": 18344, "name": "build", "run_id": 9331, "status": "success"},
            {"id": 18345, "name": "audit", "run_id": 9331, "status": "failure"},
            {"id": 18346, "name": "lint", "run_id": 9331, "status": "cancelled"}
        ]},
        "POST repos/team/project/actions/runs/9331/rerun": {"status": 204},
        "POST repos/team/project/actions/jobs/18345/rerun": {"status": 204},
        "POST repos/team/project/actions/jobs/18346/rerun": {"status": 204},
    }));
    let rerun = fixture.ok(&["ci", "rerun", "2765", "--space", &fixture.id("topic")]);
    assert_eq!(rerun["url"], url, "{rerun}");
    assert_eq!(
        writes(&fixture),
        [json!([
            "POST repos/team/project/actions/runs/9331/rerun",
            null
        ])]
    );
    let job = |id: u64, name: &str, status: &str, attempt: u64| json!({"id": id, "name": name, "run_id": 9331, "status": status, "attempt": attempt});
    let build = job(18344, "build", "success", 1);
    fixture.respond(json!({
        "GET version": {"body": {"version": "17.0.1+gitea-1.22.0"}},
        "GET repos/team/project/actions/runs?run_number=2765": {"body": {"workflow_runs": [
            {"id": 9331, "index_in_repo": 2765, "prettyref": "topic", "status": "failure"}
        ]}},
        "GET repos/team/project/actions/runs/9331/jobs": [
            {"body": [build, job(18345, "audit", "failure", 1), job(18346, "lint", "cancelled", 1)]},
            {"body": [build, job(18345, "audit", "waiting", 2), job(18346, "lint", "cancelled", 1)]},
            {"body": [build, job(18345, "audit", "waiting", 2), job(18346, "lint", "waiting", 2)]}
        ],
        "POST repos/team/project/actions/jobs/18345/rerun": {"status": 204},
        "POST repos/team/project/actions/jobs/18346/rerun": {"status": 204},
    }));
    let rerun = fixture.ok(&[
        "ci",
        "rerun",
        "2765",
        "--failed",
        "--space",
        &fixture.id("topic"),
    ]);
    assert_eq!(rerun["jobs"], json!(["audit", "lint"]), "{rerun}");
    assert_eq!(
        writes(&fixture),
        [
            json!(["POST repos/team/project/actions/jobs/18345/rerun", null]),
            json!(["POST repos/team/project/actions/jobs/18346/rerun", null])
        ]
    );
}

#[test]
fn forgejo_workspace_processes_cancel_runs_of_their_own_prs_on_any_head() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    // Forgejo names a PR run's branch as the PR, and the commit it recorded
    // need not be the PR's head.
    let run = |id: u64, number: u64, pull: u64| {
        let payload = json!({"number": pull, "pull_request": {"number": pull}});
        json!({"body": {"workflow_runs": [{"id": id, "index_in_repo": number,
            "prettyref": format!("#{pull}"), "event": "pull_request",
            "event_payload": payload.to_string(), "commit_sha": "old", "status": "waiting"}]}})
    };
    let mut other = pull(9, "open", "Other", &[]);
    other["head"]["ref"] = json!("other");
    let mut fork = pull(10, "open", "Fork", &[]);
    fork["head"]["repo"]["full_name"] = json!("someone/project");
    fixture.respond(json!({
        "GET repos/team/project/actions/runs?run_number=2765": run(9331, 2765, 8),
        "GET repos/team/project/actions/runs?run_number=2766": run(9332, 2766, 9),
        "GET repos/team/project/actions/runs?run_number=2767": run(9333, 2767, 10),
        "GET repos/team/project/pulls/8": {"body": pull(8, "open", "Fix", &[])},
        "GET repos/team/project/pulls/9": {"body": other},
        "GET repos/team/project/pulls/10": {"body": fork},
        "POST repos/team/project/actions/runs/9331/cancel": {"status": 204},
        "GET repos/team/project/actions/runs/9331/jobs": {"body": [
            {"id": 18344, "name": "rust", "run_id": 9331, "status": "cancelled"}
        ]},
    }));
    let exported = fixture.ok(&["internal", "env", &fixture.id("topic")]);
    let scope = exported["SHOAL_SCOPE_TOKEN"].as_str().unwrap();
    let cancel = |run: &str| {
        fixture.request_as(
            json!({"ci_run_action": {"space": {"space": fixture.id("topic")}, "run": run,
                "action": "cancel", "failed": false}}),
            Some(scope),
        )
    };
    let cancelled = cancel("2765");
    assert_eq!(cancelled["type"], "ci_run_acted", "{cancelled}");
    assert_eq!(
        writes(&fixture),
        [json!([
            "POST repos/team/project/actions/runs/9331/cancel",
            null
        ])]
    );
    for run in ["2766", "2767"] {
        let refused = cancel(run);
        assert_eq!(refused["type"], "error", "{refused}");
        assert!(writes(&fixture).is_empty());
    }
}

#[test]
fn forgejo_ci_runs_are_viewed_with_failed_logs_and_listed_by_branch_or_pr() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let mut head_pull = pull(8, "open", "Fix", &[]);
    head_pull["head"]["sha"] = json!("head");
    let run = json!({"id": 9331, "index_in_repo": 2765, "prettyref": "topic",
        "workflow_id": "deps.yml", "status": "failure"});
    let audit = format!(
        "{}⭐ Run Audit\nadvisory found\n⚙️ [runner]: exitcode '1': failure\n",
        "checking advisories\n".repeat(4096)
    );
    let built = (0..8192)
        .map(|line| format!("compiled crate {line}\n"))
        .collect::<String>();
    fixture.respond(json!({
        "GET repos/team/project/actions/runs?run_number=2765": {"body": {"workflow_runs": [run]}},
        "GET repos/team/project/actions/runs/9331/jobs": {"body": [
            {"id": 18344, "name": "build", "run_id": 9331, "status": "success"},
            {"id": 18345, "name": "audit", "run_id": 9331, "status": "failure"}
        ]},
        "GET repos/team/project/actions/jobs/18345/logs": {"body": audit},
        "GET repos/team/project/actions/jobs/18345": {"body": {"id": 18345, "steps": [
            {"name": "Set up job", "number": 0, "status": "success"},
            {"name": "Audit dependencies", "number": 1, "status": "failure"}
        ]}},
        "GET repos/team/project/actions/jobs/18344/logs": {"body": built},
        "GET repos/team/project/actions/runs?limit=5&page=1&ref=refs%2Fheads%2Ftopic&workflow_id=deps.yml":
            {"body": {"workflow_runs": [run], "total_count": 1}},
        "GET repos/team/project/pulls/8": {"body": head_pull},
        "GET repos/team/project/actions/runs?limit=10&page=1&head_sha=head":
            {"body": {"workflow_runs": [run], "total_count": 1}},
    }));
    let url = format!("{}/actions/runs/2765", fixture.web);
    let view =
        details(&fixture.ok(&["view", "ci2765", "--space", &fixture.id("topic")]))[0].clone();
    assert_eq!(view["url"], url, "{view}");
    assert_eq!(
        (
            &view["state"],
            &view["result"],
            &view["branch"],
            &view["workflow"]
        ),
        (
            &json!("failed"),
            &json!("failure"),
            &json!("topic"),
            &json!("deps.yml")
        )
    );
    assert_eq!(
        view["jobs"],
        json!([
            {"id": 18344, "name": "build", "state": "finished", "result": "success",
                "url": format!("{url}/jobs/0")},
            {"id": 18345, "name": "audit", "state": "failed", "result": "failure",
                "url": format!("{url}/jobs/1")}
        ])
    );
    let logs = view["logs"].as_array().unwrap();
    assert_eq!(logs.len(), 1, "{view}");
    assert_eq!(logs[0]["name"], "audit");
    // Forgejo 17 lists the job's steps, which name the failing one.
    assert_eq!(logs[0]["failure"]["step"], "Audit dependencies");
    assert_eq!(logs[0]["job_url"], format!("{url}/jobs/1"));
    assert_eq!(logs[0]["truncated"], true);
    assert!(audit.ends_with(logs[0]["text"].as_str().unwrap()), "{view}");

    let log = fixture.ok(&[
        "view",
        &url,
        "--job",
        "build",
        "--space",
        &fixture.id("topic"),
    ]);
    assert_eq!(
        (&log["text"], &log["truncated"]),
        (&json!(built), &json!(false))
    );
    let log = fixture.ok(&[
        "view",
        &url,
        "--job",
        "audit",
        "--space",
        &fixture.id("topic"),
    ]);
    assert_eq!(log["text"], audit);

    let runs = fixture.ok(&[
        "ci",
        "ls",
        "--workflow",
        "deps.yml",
        "--limit",
        "5",
        "--space",
        &fixture.id("topic"),
    ]);
    assert_eq!(
        runs,
        json!([{"url": url, "branch": "topic", "workflow": "deps.yml", "state": "failed",
            "result": "failure"}])
    );
    let runs = fixture.ok(&["ci", "ls", "--pr", "pr8", "--space", &fixture.id("topic")]);
    assert_eq!(runs[0]["url"], url, "{runs}");
    let output = fixture.run(&["ci", "ls", "--pr", "8", "--branch", "topic"]);
    assert!(!output.status.success());
    let output = fixture.run(&["ci", "ls", "--limit", "0"]);
    assert!(!output.status.success(), "{}", printed(&output));
}

#[test]
fn ci_run_views_read_every_page_of_jobs_and_tell_apart_jobs_of_one_name() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let job = |id: u64, name: &str, conclusion: &str| json!({"id": id, "name": name, "status": "completed", "conclusion": conclusion});
    let mut responses = json!({
        "GET repos/team/project/actions/runs/12": {"body": {"id": 12, "head_branch": "topic",
            "status": "completed", "conclusion": "failure",
            "html_url": "https://github.com/team/project/actions/runs/12"}},
        "GET repos/team/project/actions/jobs/1001/logs": {"body": "boom\n"},
    });
    for page in 1..=11_u64 {
        let jobs = (page * 100 - 99..=(page * 100).min(1001))
            .map(|id| match id {
                1 => job(id, "test", "success"),
                1001 => job(id, "test", "failure"),
                _ => job(id, &format!("shard {id}"), "success"),
            })
            .collect::<Vec<_>>();
        responses
            [format!("GET repos/team/project/actions/runs/12/jobs?per_page=100&page={page}")] =
            json!({"body": {"total_count": 1001, "jobs": jobs}});
    }
    fixture.respond(responses);
    let view = details(&fixture.ok(&["view", "ci12", "--space", &fixture.id("topic")]))[0].clone();
    assert_eq!(view["jobs"].as_array().unwrap().len(), 1001);
    let logs = view["logs"].as_array().unwrap();
    assert_eq!(logs.len(), 1, "{view}");
    assert_eq!(
        (&logs[0]["name"], &logs[0]["text"]),
        (&json!("test"), &json!("boom\n"))
    );

    let output = fixture.run(&[
        "view",
        "ci12",
        "--job",
        "test",
        "--space",
        &fixture.id("topic"),
    ]);
    assert!(!output.status.success(), "{}", printed(&output));
    let log = fixture.ok(&[
        "view",
        "ci12",
        "--job",
        "1001",
        "--space",
        &fixture.id("topic"),
    ]);
    assert_eq!(log["text"], "boom\n", "{log}");

    for args in [
        &["view", "ci12", "--check", "test"][..],
        &["view", "8", "--job", "test"],
    ] {
        let output = fixture.run(args);
        assert!(!output.status.success(), "{}", printed(&output));
    }
}

fn scoped(fixture: &Fixture, args: &[&str]) -> Value {
    let output = scoped_output(fixture, args);
    assert!(output.status.success(), "{args:?}: {}", printed(&output));
    serde_json::from_slice(&output.stdout).unwrap()
}

/// What `args` gives as the topic's agent, which acts as its space.
fn scoped_output(fixture: &Fixture, args: &[&str]) -> Output {
    let shoal = support::shoal_binary();
    fixture.run(
        &[
            &[
                "run",
                "--workspace",
                &fixture.id("topic"),
                "--",
                shoal,
                "--json",
            ][..],
            args,
        ]
        .concat(),
    )
}

/// The daemon's background poll, which only reads, runs whenever its pass
/// does.
fn writes(fixture: &Fixture) -> Vec<Value> {
    fixture
        .requests()
        .into_iter()
        .filter(|request| !reads(request))
        .map(|request| json!([request[0], request[1]]))
        .collect()
}

/// GitHub reads a PR's review threads with a GraphQL query.
fn reads(request: &Value) -> bool {
    let key = request[0].as_str().unwrap();
    key.starts_with("GET")
        || (key == "POST graphql"
            && request[1]["query"]
                .as_str()
                .is_some_and(|query| query.starts_with("query")))
}

fn messages(fixture: &Fixture) -> Vec<String> {
    fixture
        .ok(&["alert", "list", "--unread", "--space", &fixture.id("topic")])
        .as_array()
        .unwrap()
        .iter()
        .map(|message| message["message"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn proposed_issues_open_on_approval_with_the_users_edits() {
    let fixture = Fixture::new(Forge::GitHub, "[permissions]\nissue_open = 'propose'\n");
    let created = json!({"number": 40, "title": "Flaky test", "state": "open", "labels": []});
    fixture.respond(json!({
        "POST repos/team/project/issues": {"status": 201, "body": {"number": 40}},
        "GET repos/team/project/issues/40": {"body": created},
    }));
    let open = [
        "issue",
        "open",
        "--title",
        "Flaky",
        "--body",
        "Seen twice",
        "--label",
        "bug",
    ];
    let proposed = scoped(&fixture, &open)["proposed"].clone();
    assert_eq!(proposed["target"], "issue_open");
    assert_eq!(proposed["status"], "pending");
    assert_eq!(proposed["specification"]["issue"]["title"], "Flaky");
    assert_eq!(proposed["specification"]["workspace"]["branch"], "topic");
    assert_eq!(
        scoped(&fixture, &open)["proposed"]["selector"],
        proposed["selector"]
    );
    let linked = scoped(&fixture, &[&open[..], &["--link"]].concat())["proposed"].clone();
    assert_ne!(linked["selector"], proposed["selector"]);
    assert_eq!(linked["specification"]["link"], true);
    fixture.ok(&["approvals", "--deny", linked["selector"].as_str().unwrap()]);
    messages(&fixture);
    assert!(writes(&fixture).is_empty());
    let listed = fixture.ok(&["approvals"]);
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["space"], "topic");

    let workspace = fixture.space(&fixture.id("topic")).clone();
    let marker =
        Path::new(workspace["checkout"]["git_dir"].as_str().unwrap()).join("shoal-workspace");
    let owner = fs::read_to_string(&marker).unwrap();
    fs::write(&marker, "another-workspace\n").unwrap();
    let id = proposed["selector"].as_str().unwrap().to_owned();
    let refused = fixture.run(&["approvals", "--approve", &id]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    assert!(writes(&fixture).is_empty());
    fs::write(&marker, owner).unwrap();

    let approved = fixture.ok(&["approvals", "--approve", &id, "--title", "Flaky test"]);
    let url = format!("{}/issues/40", fixture.web);
    assert_eq!(approved["status"], "approved");
    assert_eq!(approved["url"], url);
    assert_eq!(
        writes(&fixture),
        [json!(["POST repos/team/project/issues",
            {"title": "Flaky test", "body": "Seen twice", "labels": ["bug"]}])]
    );
    assert_eq!(fixture.ok(&["approvals"]), json!([]));
    assert_eq!(
        fixture.space(&fixture.id("topic"))["links"]["opened"],
        json!([{"kind": "issue", "url": url, "title": "Flaky test"}])
    );
    let told = messages(&fixture);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains(&id), "{told:?}");
    assert!(told[0].ends_with(&format!("{url} was opened.")), "{told:?}");

    let direct = fixture.ok(&[
        "issue",
        "open",
        "--space",
        &fixture.id("topic"),
        "--title",
        "Flaky test",
    ]);
    assert_eq!(direct["created"], true);
}

fn chat_issue_open(config: &str) -> (std::process::Output, Vec<Value>) {
    let fixture = Fixture::new(Forge::Forgejo, config);
    let (mut agent, chat) = fixture.run_chat("planning", &[]);
    let scope = fixture.request(json!({"issue_scope": {"space": chat}}));
    let token = scope["data"].as_str().unwrap().to_owned();
    let created = json!({"number": 40, "title": "Flaky", "state": "open", "labels": []});
    fixture.respond(json!({
        "POST repos/team/project/issues": {"status": 201, "body": {"number": 40}},
        "GET repos/team/project/issues/40": {"body": created},
    }));
    fixture.requests();
    let output = fixture
        .command()
        .current_dir(fixture.root.path())
        .env("SHOAL_SPACE", &chat)
        .env("SHOAL_SCOPE_TOKEN", &token)
        .args(["--json", "issue", "open", "--title", "Flaky"])
        .output()
        .unwrap();
    let posts = (fixture.requests().into_iter())
        .filter(|request| request[0] == "POST repos/team/project/issues")
        .map(|request| request[2].clone())
        .collect();
    agent.kill().unwrap();
    agent.wait().unwrap();
    (output, posts)
}

#[test]
fn a_chats_change_signs_in_with_the_agent_token() {
    let (output, posts) = chat_issue_open(AGENT_TOKEN);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(posts, [json!("token agenttoken")]);
}

#[test]
fn a_chats_change_without_an_agent_token_names_it() {
    let (output, posts) = chat_issue_open(
        "[machine.forges.\"{forge}\"]\ntype = \"{type}\"\nuser_token = \"usertoken\"\n",
    );
    assert!(!output.status.success(), "{}", printed(&output));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("set agent_token under [machine.forges.")
            && stderr.contains("agent_token = { same_as = ")
            && stderr.contains("shoal config reload"),
        "{stderr}"
    );
    assert!(posts.is_empty(), "{posts:?}");
}

#[test]
fn a_chats_change_takes_the_users_login_by_same_as() {
    let (output, posts) = chat_issue_open(
        "[machine.forges.\"{forge}\"]\ntype = \"{type}\"\nuser_token = \"usertoken\"\n\
         agent_token = { same_as = \"user_token\" }\n",
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(posts, [json!("token usertoken")]);
}

#[test]
fn a_chats_proposed_issue_opens_from_its_checkout_on_approval() {
    let fixture = Fixture::new(Forge::GitHub, "[permissions]\nissue_open = 'propose'\n");
    let (mut agent, chat) = fixture.run_chat("planning", &[]);
    let scope = fixture.request(json!({"issue_scope": {"space": chat}}));
    let token = scope["data"].as_str().unwrap().to_owned();
    let created = json!({"number": 40, "title": "Flaky", "state": "open", "labels": []});
    fixture.respond(json!({
        "POST repos/team/project/issues": {"status": 201, "body": {"number": 40}},
        "GET repos/team/project/issues/40": {"body": created},
    }));
    let in_chat = |args: &[&str]| {
        let output = fixture
            .command()
            .current_dir(&fixture.repo)
            .env("SHOAL_SPACE", &chat)
            .env("SHOAL_SCOPE_TOKEN", &token)
            .arg("--json")
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {}", printed(&output));
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let proposed = in_chat(&["issue", "open", "--title", "Flaky", "--link"])["proposed"].clone();
    assert_eq!(proposed["space"], "planning", "{proposed}");
    assert!(
        proposed["specification"].get("workspace").is_none(),
        "{proposed}"
    );
    assert_eq!(proposed["specification"].get("commit"), None);
    let other = in_chat(&["issue", "open", "--title", "Noise"])["proposed"]["selector"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(writes(&fixture).is_empty());
    assert_eq!(in_chat(&["approvals"]).as_array().unwrap().len(), 2);
    in_chat(&["approvals", "withdraw", &other]);
    let id = proposed["selector"].as_str().unwrap().to_owned();
    let listed: Vec<_> = (in_chat(&["approvals"]).as_array().unwrap().iter())
        .map(|request| request["selector"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(listed, std::slice::from_ref(&id));

    let approved = fixture.ok(&["approvals", "--approve", &id]);
    let url = format!("{}/issues/40", fixture.web);
    assert_eq!(approved["url"], url, "{approved}");
    let posted: Vec<_> = writes(&fixture)
        .iter()
        .map(|write| write[0].clone())
        .collect();
    assert_eq!(posted, [json!("POST repos/team/project/issues")]);
    let chats = fixture.chats();
    let links = &chats[0]["links"];
    assert_eq!(links["issues"][0]["url"], json!(url), "{chats}");
    assert_eq!(links["opened"], json!([]), "{chats}");
    let told: Vec<_> = (fixture
        .ok(&[
            "alert",
            "list",
            "--unread",
            "--space",
            &fixture.id("planning"),
        ])
        .as_array()
        .unwrap()
        .iter())
    .map(|message| message["message"].as_str().unwrap().to_owned())
    .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains(&id), "{told:?}");
    assert!(
        told[0].ends_with(&format!("{url} was opened and linked.")),
        "{told:?}"
    );
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn a_parent_with_the_permission_opens_a_proposal_below_it_with_its_edits() {
    let config = "[permissions]\nissue_open = 'propose'\n\
                  [modes.chat.permissions]\nissue_open = 'direct'\n";
    let fixture = Fixture::new(Forge::GitHub, config);
    let (mut agent, chat) = fixture.run_chat("lead", &[]);
    let repo = fixture.repo.to_str().unwrap();
    fixture.started(&[repo, "--branch", "helper", "--parent", &fixture.id("lead")]);
    let working = fixture.request(
        json!({"set_agent_state": {"workspace": fixture.id("helper"),
        "state": "working"}}),
    );
    assert_eq!(working["type"], "agent_status", "{working}");
    let shoal = support::shoal_binary();
    let open = [
        "run",
        "--workspace",
        &fixture.id("helper"),
        "--",
        shoal,
        "--json",
        "issue",
        "open",
        "--title",
        "Flaky",
        "--body",
        "Seen twice",
    ];
    let output = fixture.run(&open);
    assert!(output.status.success(), "{}", printed(&output));
    let proposed: Value = serde_json::from_slice(&output.stdout).unwrap();
    let id = proposed["proposed"]["selector"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(writes(&fixture).is_empty());

    let created = json!({"number": 40, "title": "Flaky test", "state": "open", "labels": []});
    fixture.respond(json!({
        "POST repos/team/project/issues": {"status": 201, "body": {"number": 40}},
        "GET repos/team/project/issues/40": {"body": created},
    }));
    let scope = fixture.request(json!({"issue_scope": {"space": chat}}));
    let token = scope["data"].as_str().unwrap().to_owned();
    let output = fixture
        .command()
        .current_dir(&fixture.repo)
        .env("SHOAL_SPACE", &chat)
        .env("SHOAL_SCOPE_TOKEN", &token)
        .args([
            "--json",
            "approvals",
            "--approve",
            &id,
            "--title",
            "Flaky test",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let approved: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(approved["status"], "approved", "{approved}");
    assert_eq!(
        writes(&fixture),
        [json!(["POST repos/team/project/issues",
            {"title": "Flaky test", "body": "Seen twice", "labels": []}])]
    );
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn denied_and_duplicate_issue_proposals_reach_the_agent_and_outlive_the_workspace() {
    let fixture = Fixture::new(Forge::GitHub, "[permissions]\nissue_open = 'propose'\n");
    let issue = |number: u64, title: &str| json!({"body": {"number": number, "title": title, "state": "open", "labels": []}});
    let mut responses = json!({
        "POST repos/team/project/issues": {"status": 201, "body": {"number": 40}},
        "GET repos/team/project/issues/40": issue(40, "Flaky"),
        "GET repos/team/project/issues/12": issue(12, "Known"),
        "POST repos/team/project/issues/12/comments": {"status": 201, "body": {"id": 1}},
        "POST repos/team/project/issues/40/comments": {"status": 500,
            "body": {"message": "unavailable"}},
    });
    fixture.respond(responses.clone());
    let propose = |title: &str, body: &str| {
        let open = ["issue", "open", "--title", title, "--body", body];
        scoped(&fixture, &open)["proposed"]["selector"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let flaky = propose("Flaky", "");
    let again = propose("Flaky again", "Also on CI");
    let known = propose("Known", "");
    let noise = propose("Noise", "");

    fixture.ok(&["approvals", "--deny", &noise, "--reason", "Not a bug"]);
    let denied = fixture.ok(&["approvals", "--deny", &known, "--duplicate-of", "12"]);
    assert_eq!(denied["url"], format!("{}/issues/12", fixture.web));
    let finding = |title: &str, body: &str| {
        format!(
            "Space topic proposed this as a separate issue, which was marked as a duplicate.\n\n### {title}\n{body}"
        )
    };
    assert_eq!(
        writes(&fixture),
        [json!(["POST repos/team/project/issues/12/comments",
            {"body": finding("Known", "")}])]
    );
    fixture.ok(&[
        "approvals",
        "--deny",
        &again,
        "--duplicate-of-approval",
        &flaky,
    ]);
    assert!(writes(&fixture).is_empty());
    let told = messages(&fixture);
    let duplicate = format!("duplicate of {}/issues/12", fixture.web);
    let expected = [
        (&noise, "Reason: Not a bug".to_owned()),
        (&known, duplicate),
        (&again, format!("duplicate of approval {flaky}")),
    ];
    assert_eq!(told.len(), expected.len(), "{told:?}");
    for (message, (id, outcome)) in told.iter().zip(expected) {
        assert!(
            message.contains(id.as_str()) && message.contains(&outcome),
            "{told:?}"
        );
    }

    fixture.ok(&["rm", "--wait", &fixture.id("topic"), "--yes"]);
    let listed = fixture.ok(&["approvals"]);
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["selector"].as_str().unwrap().to_owned(), flaky);
    assert_eq!(listed[0]["space_removed"], true);
    let inbox = fixture.ok(&["inbox"]);
    assert_eq!(inbox[0]["kind"], "approval", "{inbox}");
    assert_eq!(inbox.as_array().unwrap().len(), 1);
    let other = repository_with(fixture.root.path(), "other", &[("tracked", "other\n")]);
    fixture.ok(&["repo", "add", other.to_str().unwrap()]);
    let filtered = |repo: &Path| fixture.ok(&["inbox", "--repo", repo.to_str().unwrap()]);
    assert_eq!(filtered(&other), json!([]));
    assert_eq!(filtered(&fixture.repo).as_array().unwrap().len(), 1);
    let blank = fixture.run(&["approvals", "--approve", "--title", " "]);
    assert!(!blank.status.success(), "{}", printed(&blank));
    let comment = json!(["POST repos/team/project/issues/40/comments",
        {"body": finding("Flaky again", "\nAlso on CI\n")}]);
    let failed = fixture.run(&["approvals", "--approve", &flaky]);
    assert!(!failed.status.success(), "{}", printed(&failed));
    assert_eq!(
        writes(&fixture),
        [
            json!(["POST repos/team/project/issues", {"title": "Flaky", "body": "", "labels": []}]),
            comment.clone(),
        ]
    );
    let url = format!("{}/issues/40", fixture.web);
    assert_eq!(fixture.ok(&["approvals"])[0]["url"], url);
    responses["POST repos/team/project/issues/40/comments"] =
        json!({"status": 201, "body": {"id": 2}});
    fixture.respond(responses);
    let approved = fixture.ok(&["approvals", "--approve", &flaky]);
    assert_eq!(approved["url"], url);
    assert_eq!(writes(&fixture), [comment]);
    assert_eq!(fixture.ok(&["approvals"]), json!([]));
}

#[test]
fn proposed_prs_wait_for_approval_at_their_commit() {
    let fixture = Fixture::new(Forge::GitHub, "[permissions]\npr_open = 'propose'\n");
    let root = fixture.root.path();
    let remote = root.join("remote.git");
    git(root, &["init", "--bare", "-q", remote.to_str().unwrap()]);
    git(
        &fixture.repo,
        &["config", "remote.origin.pushurl", remote.to_str().unwrap()],
    );
    fixture.respond(json!({
        "GET repos/team/project/pulls?state=open&head=team%3Atopic": {"body": []},
        "POST repos/team/project/pulls": {"status": 201, "body": {"number": 9}},
        "GET repos/team/project/pulls/9": {"body": pull(9, "open", "Fix", &[])},
    }));
    let workspace = fixture.space(&fixture.id("topic")).clone();
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    let head = || git(&path, &["rev-parse", "HEAD"]).trim().to_owned();

    let first = scoped(&fixture, &["pr", "open"])["proposed"].clone();
    assert_eq!(first["target"], "pr_open");
    assert_eq!(first["specification"]["commit"], head());
    assert_eq!(first["specification"]["pull"]["head"], "topic");
    assert_eq!(
        git(&remote, &["rev-parse", "refs/heads/topic"]).trim(),
        head()
    );
    assert!(writes(&fixture).is_empty());
    assert_eq!(
        fixture.section(&fixture.id("topic"), "cleanup")["reason"]["reason"],
        "pr_proposal"
    );

    git_with_identity(&path, &["commit", "-q", "--allow-empty", "-m", "more"]);
    let first_id = first["selector"].as_str().unwrap().to_owned();
    let stale = fixture.run(&["approvals", "--approve", &first_id]);
    assert!(!stale.status.success(), "{}", printed(&stale));
    assert!(writes(&fixture).is_empty());
    assert_eq!(messages(&fixture).len(), 1);
    let second = scoped(&fixture, &["pr", "open"])["proposed"].clone();
    assert_ne!(second["selector"], first["selector"]);
    assert_eq!(second["specification"]["commit"], head());

    let pushed = git_with_identity(
        &path,
        &[
            "commit-tree",
            "-p",
            "HEAD",
            "-m",
            "elsewhere",
            "HEAD^{tree}",
        ],
    );
    let target = format!("{}:refs/heads/topic", pushed.trim());
    git(&path, &["push", "-q", remote.to_str().unwrap(), &target]);
    let second_id = second["selector"].as_str().unwrap().to_owned();
    let stale = fixture.run(&["approvals", "--approve", &second_id]);
    assert!(!stale.status.success(), "{}", printed(&stale));
    assert!(writes(&fixture).is_empty());
    assert_eq!(messages(&fixture).len(), 1);
    git(&path, &["reset", "-q", "--hard", pushed.trim()]);
    let second = scoped(&fixture, &["pr", "open"])["proposed"].clone();
    assert_eq!(second["specification"]["commit"], head());

    let approved = fixture.ok(&[
        "approvals",
        "--approve",
        second["selector"].as_str().unwrap(),
        "--title",
        "Fix",
    ]);
    let url = format!("{}/pull/9", fixture.web);
    assert_eq!(approved["url"], url);
    assert_eq!(
        writes(&fixture),
        [json!(["POST repos/team/project/pulls",
            {"title": "Fix", "body": "", "head": "topic", "base": "main", "draft": false}])]
    );
    assert_eq!(
        fixture.space(&fixture.id("topic"))["links"]["prs"],
        json!([{"kind": "pr", "url": url, "title": "Fix"}])
    );
    let messages = messages(&fixture);
    assert!(messages[0].contains(&url), "{}", messages[0]);
    let listed = fixture.ok(&["approvals"]);
    let statuses: Vec<_> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["status"])
        .collect();
    assert_eq!(statuses, ["outdated", "outdated"]);
}

#[test]
fn a_proposed_fork_pr_opens_only_at_the_commit_the_fork_has() {
    let fixture = Fixture::new(Forge::GitHub, "[permissions]\npr_open = 'propose'\n");
    let root = fixture.root.path();
    let config = |args: &[&str]| git(&fixture.repo, args);
    for owner in ["alice", "bob"] {
        let bare = root.join(format!("{owner}.git"));
        git(root, &["init", "--bare", "-q", bare.to_str().unwrap()]);
        let url = format!("https://github.com/{owner}/project");
        config(&["remote", "add", owner, &url]);
        config(&[
            "config",
            &format!("remote.{owner}.pushurl"),
            bare.to_str().unwrap(),
        ]);
    }
    config(&["config", "remote.pushDefault", "alice"]);
    let workspace = fixture.space(&fixture.id("topic")).clone();
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    let head = git(&path, &["rev-parse", "HEAD"]).trim().to_owned();
    let mut opened = pull(9, "open", "Fix", &[]);
    opened["head"]["repo"]["full_name"] = json!("alice/project");
    let respond = |fork_commit: &str| {
        fixture.respond(json!({
            "GET repos/team/project/pulls?state=open&head=alice%3Atopic": {"body": []},
            "GET repos/team/project/pulls?state=open&head=bob%3Atopic": {"body": []},
            "GET repos/alice/project/branches/topic": {"body": {"commit": {"sha": fork_commit}}},
            "POST repos/team/project/pulls": {"status": 201, "body": {"number": 9}},
            "GET repos/team/project/pulls/9": {"body": opened},
        }))
    };
    let outdated = |id: &Value| {
        let stale = fixture.run(&["approvals", "--approve", id.as_str().unwrap()]);
        assert!(!stale.status.success(), "{}", printed(&stale));
        assert!(writes(&fixture).is_empty());
    };
    respond(&head);
    let proposed = scoped(&fixture, &["pr", "open"])["proposed"].clone();
    assert_eq!(
        proposed["specification"]["pull"]["head_repository"],
        "alice/project"
    );

    let bob = root.join("bob.git");
    git(
        &path,
        &["push", "-q", bob.to_str().unwrap(), "HEAD:refs/heads/topic"],
    );
    config(&["config", "remote.pushDefault", "bob"]);
    let reproposed = scoped(&fixture, &["pr", "open"])["proposed"].clone();
    assert_ne!(reproposed["selector"], proposed["selector"]);
    assert_eq!(
        reproposed["specification"]["pull"]["head_repository"],
        "bob/project"
    );
    outdated(&proposed["selector"]);
    config(&["config", "remote.pushDefault", "alice"]);

    respond(&"0".repeat(40));
    let proposed = scoped(&fixture, &["pr", "open"])["proposed"].clone();
    outdated(&proposed["selector"]);

    respond(&head);
    let proposed = scoped(&fixture, &["pr", "open"])["proposed"].clone();
    fixture.ok(&[
        "approvals",
        "--approve",
        proposed["selector"].as_str().unwrap(),
        "--title",
        "Fix",
    ]);
    let created = writes(&fixture);
    assert_eq!(created[0][1]["head"], "alice:topic", "{created:?}");
}

#[test]
fn proposed_issues_keep_their_attachments_until_decided() {
    let fixture = Fixture::new(Forge::GitHub, "[permissions]\nissue_open = 'propose'\n");
    let [note, image, _] = attachment_files(&fixture);
    let uploads = "POST https://uploads.github.com/user-attachments/assets";
    fixture.respond(json!({
        "GET repos/team/project": {"body": {"id": 42}},
        format!("{uploads}?name=login.png&content_type=image%2Fpng&repository_id=42"):
            {"body": {"url": "https://github.com/user-attachments/assets/1"}},
        "POST repos/team/project/issues": {"status": 201, "body": {"number": 40}},
        "GET repos/team/project/issues/40": {"body": {"number": 40, "title": "Login",
            "state": "open", "labels": []}},
    }));
    let open = [
        "issue",
        "open",
        "--title",
        "Login",
        "--body-file",
        &note,
        "--attach",
        &image,
    ];
    let proposed = scoped(&fixture, &open)["proposed"].clone();
    assert_eq!(
        scoped(&fixture, &open)["proposed"]["selector"],
        proposed["selector"]
    );
    let kept = proposed["specification"]["issue"]["attachments"][0]["path"]
        .as_str()
        .unwrap()
        .to_owned();
    let copies = Path::new(&kept).ancestors().nth(3).unwrap().to_owned();
    assert!(copies.ends_with(".proposals"), "{kept}");
    assert!(
        !copies.starts_with(fixture.root.path().join("state")),
        "{kept}"
    );
    let body = proposed["specification"]["issue"]["body"].as_str().unwrap();
    assert!(body.contains(&kept), "{body}");

    fs::write(&image, "png2").unwrap();
    let changed = scoped(&fixture, &open)["proposed"].clone();
    assert_ne!(changed["selector"], proposed["selector"]);
    assert_eq!(fs::read_to_string(&kept).unwrap(), "png");
    fixture.ok(&["approvals", "--deny", changed["selector"].as_str().unwrap()]);

    fs::remove_dir_all(fixture.root.path().join("shots")).unwrap();
    fixture.ok(&[
        "approvals",
        "--approve",
        proposed["selector"].as_str().unwrap(),
    ]);
    let sent: Vec<_> = fixture
        .requests()
        .into_iter()
        .filter(|request| request[0].as_str().unwrap().starts_with("POST"))
        .map(|request| request[1].clone())
        .collect();
    assert_eq!(
        sent,
        [
            json!({"file": "login.png", "type": "image/png", "bytes": 3}),
            json!({"title": "Login", "labels": [],
                "body": "Before:\n\n![The error](https://github.com/user-attachments/assets/1)\n"}),
        ]
    );
    let left = fs::read_dir(&copies).unwrap();
    assert_eq!(
        left.filter(|entry| entry.as_ref().unwrap().path().is_dir())
            .count(),
        0
    );
}

#[test]
fn an_issue_approval_that_fails_after_opening_finishes_on_retry() {
    let fixture = Fixture::new(Forge::Forgejo, "[permissions]\nissue_open = 'propose'\n");
    let mut responses = json!({
        "POST repos/team/project/issues": {"status": 201, "body": {"number": 40}},
        "PUT repos/team/project/issues/40/labels": {"status": 500,
            "body": {"message": "unavailable"}},
        "GET repos/team/project/issues/40": {"body": {"number": 40, "title": "Flaky",
            "state": "open", "labels": [{"name": "bug"}]}},
    });
    fixture.respond(responses.clone());
    let open = ["issue", "open", "--title", "Flaky", "--label", "bug"];
    let id = scoped(&fixture, &open)["proposed"]["selector"]
        .as_str()
        .unwrap()
        .to_owned();
    let failed = fixture.run(&["approvals", "--approve", &id]);
    assert!(!failed.status.success(), "{}", printed(&failed));
    let url = format!("{}/issues/40", fixture.web);
    assert_eq!(fixture.ok(&["approvals"])[0]["url"], url);
    let posted: Vec<_> = writes(&fixture).iter().map(|w| w[0].clone()).collect();
    assert_eq!(
        posted,
        [
            "POST repos/team/project/issues",
            "PUT repos/team/project/issues/40/labels"
        ]
    );

    responses["PUT repos/team/project/issues/40/labels"] = json!({"body": []});
    fixture.respond(responses);
    assert_eq!(fixture.ok(&["approvals", "--approve", &id])["url"], url);
    assert_eq!(
        writes(&fixture),
        [json!(["PUT repos/team/project/issues/40/labels", {"labels": ["bug"]}])]
    );
}

#[test]
fn a_pr_approval_that_fails_after_opening_finishes_on_retry() {
    let fixture = Fixture::new(Forge::GitHub, "[permissions]\npr_open = 'propose'\n");
    let root = fixture.root.path();
    let remote = root.join("remote.git");
    git(root, &["init", "--bare", "-q", remote.to_str().unwrap()]);
    git(
        &fixture.repo,
        &["config", "remote.origin.pushurl", remote.to_str().unwrap()],
    );
    let mut responses = json!({
        "GET repos/team/project/pulls?state=open&head=team%3Atopic": {"body": []},
        "POST repos/team/project/pulls": {"status": 201, "body": {"number": 9}},
        "GET repos/team/project/pulls/9": {"body": pull(9, "open", "initial", &["bug"])},
        "PUT repos/team/project/issues/9/labels": {"status": 500,
            "body": {"message": "unavailable"}},
    });
    fixture.respond(responses.clone());
    let id = scoped(&fixture, &["pr", "open", "--label", "bug"])["proposed"]["selector"]
        .as_str()
        .unwrap()
        .to_owned();
    let failed = fixture.run(&["approvals", "--approve", &id]);
    assert!(!failed.status.success(), "{}", printed(&failed));
    let url = format!("{}/pull/9", fixture.web);
    assert_eq!(fixture.ok(&["approvals"])[0]["url"], url);
    let posted: Vec<_> = writes(&fixture).iter().map(|w| w[0].clone()).collect();
    assert_eq!(
        posted,
        [
            "POST repos/team/project/pulls",
            "PUT repos/team/project/issues/9/labels"
        ]
    );

    responses["PUT repos/team/project/issues/9/labels"] = json!({"body": []});
    fixture.respond(responses);

    let shoal = support::shoal_binary();
    let topic = fixture.id("topic");
    let rename = |to: &str| {
        let renamed = fixture.run(&[
            "run",
            "--workspace",
            &topic,
            "--",
            shoal,
            "--json",
            "branch",
            "rename",
            to,
        ]);
        assert!(renamed.status.success(), "{}", printed(&renamed));
    };
    rename("renamed");
    let refused = fixture.run(&["approvals", "--approve", &id]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    rename("topic");
    assert_eq!(fixture.ok(&["approvals", "--approve", &id])["url"], url);
    assert_eq!(
        writes(&fixture),
        [json!(["PUT repos/team/project/issues/9/labels", {"labels": ["bug"]}])]
    );
    assert_eq!(
        fixture.space(&fixture.id("topic"))["links"]["prs"],
        json!([{"kind": "pr", "url": url, "title": "initial"}])
    );
}

#[test]
fn a_finding_that_reached_the_forge_is_not_posted_again() {
    let fixture = Fixture::new(Forge::GitHub, "[permissions]\nissue_open = 'propose'\n");
    let issue = json!({"body": {"number": 40, "title": "Flaky", "state": "open", "labels": []}});
    fixture.respond(json!({
        "POST repos/team/project/issues": {"status": 201, "body": {"number": 40}},
        "GET repos/team/project/issues/40": [issue, issue,
            {"status": 403, "body": {"message": "unavailable"}}],
        "POST repos/team/project/issues/40/comments": {"status": 201, "body": {"id": 1}},
    }));
    let propose = |title: &str| {
        let open = ["issue", "open", "--title", title];
        scoped(&fixture, &open)["proposed"]["selector"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let flaky = propose("Flaky");
    let again = propose("Flaky again");
    fixture.ok(&[
        "approvals",
        "--deny",
        &again,
        "--duplicate-of-approval",
        &flaky,
    ]);
    let approved = fixture.ok(&["approvals", "--approve", &flaky]);
    assert!(
        approved["warnings"][0]
            .as_str()
            .unwrap()
            .contains("unavailable"),
        "{approved}"
    );
    let posted: Vec<_> = writes(&fixture).iter().map(|w| w[0].clone()).collect();
    assert_eq!(
        posted,
        [
            "POST repos/team/project/issues",
            "POST repos/team/project/issues/40/comments"
        ]
    );
    assert_eq!(fixture.ok(&["approvals"]), json!([]));
}

#[test]
fn issues_open_from_a_registered_checkout_under_its_settings() {
    let fixture = Fixture::new(
        Forge::GitHub,
        "[permissions]\nissue_open = 'propose'\n[issue]\nrequired_labels = ['type/']\n",
    );
    fixture.respond(json!({
        "POST repos/team/project/issues": {"status": 201, "body": {"number": 40}},
        "GET repos/team/project/issues/40": {"body": {"number": 40, "title": "Flaky",
            "state": "open", "labels": [{"name": "type/bug"}]}},
    }));
    let open_in = |directory: &Path, args: &[&str]| {
        let open = ["issue", "open", "--title", "Flaky"];
        let output = fixture
            .command()
            .current_dir(directory)
            .args([&open[..], args].concat())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        (output, stderr)
    };

    let (output, stderr) = open_in(fixture.root.path(), &["--label", "type/bug"]);
    assert!(!output.status.success(), "{stderr}");
    let (_, stderr) = open_in(&fixture.repo, &["--label", "bug"]);
    assert!(stderr.contains("type/"), "{stderr}");
    let (output, stderr) = open_in(&fixture.repo, &["--label", "type/bug", "--link"]);
    assert!(!output.status.success(), "{stderr}");
    let repository = fixture.space(&fixture.id("topic"))["repository_id"].clone();
    let method = json!({"open_issue": {"checkout": repository, "repository": null,
        "link": false, "issue": {"title": "Flaky", "body": "", "labels": ["type/bug"]}}});
    let scope = fixture.ok(&["internal", "env", &fixture.id("topic")])["SHOAL_SCOPE_TOKEN"].clone();
    let scoped = fixture.request_as(method, scope.as_str());
    assert_eq!(scoped["type"], "error", "{scoped}");
    assert!(writes(&fixture).is_empty());

    let (output, stderr) = open_in(&fixture.repo, &["--label", "type/bug", "--json"]);
    assert!(output.status.success(), "{stderr}");
    let opened: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(opened["linked"], false);
    assert_eq!(opened["url"], format!("{}/issues/40", fixture.web));
    assert_eq!(
        writes(&fixture),
        [json!(["POST repos/team/project/issues",
            {"title": "Flaky", "body": "", "labels": ["type/bug"]}])]
    );
    assert_eq!(
        fixture.space(&fixture.id("topic"))["links"]["opened"],
        json!([])
    );
}

fn checkout_comment(config: &str) -> (std::process::Output, Vec<Value>) {
    let fixture = Fixture::new(Forge::Forgejo, config);
    fixture.respond(json!({
        "GET repos/team/project/issues/40": {"body": {"number": 40, "title": "Flaky",
            "state": "open", "labels": []}},
        "POST repos/team/project/issues/40/comments": {"status": 201, "body": {"id": 1}},
    }));
    let output = fixture
        .command()
        .current_dir(&fixture.repo)
        .args(["--json", "send", "i40", "Seen"])
        .output()
        .unwrap();
    let posts = (fixture.requests().into_iter())
        .filter(|request| request[0] == "POST repos/team/project/issues/40/comments")
        .map(|request| request[2].clone())
        .collect();
    (output, posts)
}

#[test]
fn the_users_checkout_changes_use_the_users_login() {
    let (output, posts) = checkout_comment(AGENT_TOKEN);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(posts, [json!("token usertoken")]);
}

#[test]
fn the_users_checkout_changes_need_no_agent_token() {
    let (output, posts) = checkout_comment(
        "[machine.forges.\"{forge}\"]\ntype = \"{type}\"\nuser_token = \"usertoken\"\n",
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(posts, [json!("token usertoken")]);
}

#[test]
fn item_commands_act_from_a_registered_checkout() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let mut responses = review_discussion("repos/team/project/pulls/8");
    let checkout = json!({
        "GET repos/team/project/issues/40": {"body": {"number": 40, "title": "Flaky",
            "state": "open", "labels": []}},
        "POST repos/team/project/issues/40/comments": {"status": 201, "body": {"id": 1}},
        github_text_search("repo:team/project is:issue is:open flaky", 1):
            {"body": {"items": [{"number": 40, "title": "Flaky", "state": "open", "labels": []}]}},
        "GET repos/team/project/pulls/8": {"body": pull(8, "open", "Fix", &[])},
        "GET repos/team/project": {"body": {"owner": {"login": "team", "type": "User"}}},
        "GET repos/team/project/assignees?per_page=100&page=1": {"body": [{"login": "kim"}]},
        "POST graphql": {"body": {"data": {"repository": {"pullRequest": {"reviewThreads": {
            "pageInfo": {"hasNextPage": false, "endCursor": null},
            "nodes": [{"id": "T_1", "isResolved": false,
                "comments": {"nodes": [{"databaseId": 5}, {"databaseId": 6}]}}]}}}}}},
    });
    responses
        .as_object_mut()
        .unwrap()
        .extend(checkout.as_object().unwrap().clone());
    fixture.respond(responses);
    let in_checkout = |args: &[&str]| {
        fixture
            .command()
            .current_dir(&fixture.repo)
            .args(args)
            .output()
            .unwrap()
    };

    let commented = in_checkout(&["--json", "send", "i40", "Seen"]);
    assert!(commented.status.success(), "{}", printed(&commented));
    assert_eq!(
        writes(&fixture),
        [json!(["POST repos/team/project/issues/40/comments", {"body": "Seen"}])]
    );
    let listed = in_checkout(&["--json", "issue", "ls", "flaky"]);
    let listed = succeeded_json("issue ls", &listed);
    assert_eq!(listed[0]["url"], format!("{}/issues/40", fixture.web));
    let viewed = in_checkout(&["--json", "view", "i40", "--no-comments"]);
    let viewed = details(&succeeded_json("view i40", &viewed));
    assert_eq!(viewed[0]["url"], format!("{}/issues/40", fixture.web));
    let reviewers = in_checkout(&["--json", "pr", "reviewers", "8"]);
    let reviewers = succeeded_json("pr reviewers", &reviewers);
    assert_eq!(reviewers[0]["name"], "kim", "{reviewers}");
    let resolved = in_checkout(&["--json", "resolve", "pr8/post3"]);
    assert!(resolved.status.success(), "{}", printed(&resolved));
    fixture.respond(json!({
        "GET repos/team/tool/labels?per_page=100&page=1": {"body": [{"name": "bug"}]},
        "GET repos/team/tool": {"body": {"name": "tool"}},
    }));
    let labels = in_checkout(&["--json", "label", "ls", "--repo", "team/tool"]);
    let labels = succeeded_json("label ls", &labels);
    assert_eq!(labels[0]["name"], "bug", "{labels}");
    let api = [
        "--json",
        "forge",
        "api",
        "repos/{owner}/{repo}",
        "--repo",
        "team/tool",
    ];
    let read = succeeded_json("forge api", &in_checkout(&api));
    assert_eq!(read, json!({"name": "tool"}));
    for args in [&["issue", "close"][..], &["view"]] {
        let refused = in_checkout(args);
        assert!(!refused.status.success(), "{args:?}: {}", printed(&refused));
    }
}

#[test]
fn item_commands_act_in_a_named_repository_without_a_workspace() {
    let fixture = Fixture::new(Forge::GitHub, "");
    let mut open = pull(8, "open", "Fix", &[]);
    open["head"]["sha"] = json!("head");
    fixture.respond(json!({
        "GET repos/team/project/issues/40": {"body": {"number": 40, "title": "Flaky",
            "state": "open", "labels": []}},
        "POST repos/team/project/issues/40/comments": {"status": 201, "body": {"id": 1}},
        github_text_search("repo:team/project is:issue is:open flaky", 1):
            {"body": {"items": [{"number": 40, "title": "Flaky", "state": "open", "labels": []}]}},
        "GET repos/team/project/labels?per_page=100&page=1": {"body": [{"name": "bug"}]},
        "GET repos/team/project/pulls/8": {"body": open},
        "GET repos/team/project/commits/head/check-runs?filter=latest&per_page=100": {"body": {
            "total_count": 1, "check_runs": [{"name": "rust", "status": "completed",
                "conclusion": "failure",
                "details_url": "https://github.com/team/project/actions/runs/1/job/11"}]}},
        "GET repos/team/project/commits/head/status?per_page=100":
            {"body": {"total_count": 0, "statuses": []}},
        "POST repos/team/project/actions/jobs/11/rerun": {"status": 201},
    }));
    let outside = |args: &[&str]| {
        fixture
            .command()
            .current_dir(fixture.root.path())
            .args(args)
            .output()
            .unwrap()
    };
    let read = |args: &[&str]| {
        let output = outside(&[&["--json"][..], args].concat());
        assert!(output.status.success(), "{args:?}: {}", printed(&output));
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };

    let url = format!("{}/issues/40", fixture.web);
    read(&["send", &url, "Seen"]);
    assert_eq!(
        writes(&fixture),
        [json!(["POST repos/team/project/issues/40/comments", {"body": "Seen"}])]
    );
    let listed = read(&["issue", "ls", "flaky", "--repo", "repo"]);
    assert_eq!(listed[0]["url"], format!("{}/issues/40", fixture.web));
    let labels = read(&["label", "ls", "--repo", "repo"]);
    assert_eq!(labels[0]["name"], "bug", "{labels}");
    let viewed = details(&read(&["view", &url, "--no-comments"]));
    assert_eq!(viewed[0]["title"], "Flaky", "{viewed}");
    fixture.requests();
    let rerun = read(&[
        "ci", "rerun", "--pr", "8", "--check", "rust", "--repo", "repo",
    ]);
    assert_eq!(rerun["checks"], json!(["rust"]), "{rerun}");
    assert_eq!(
        writes(&fixture),
        [json!([
            "POST repos/team/project/actions/jobs/11/rerun",
            null
        ])]
    );
    assert!(
        !fixture
            .events()
            .iter()
            .any(|event| event["kind"] == "item_changed"),
        "{:?}",
        fixture.events()
    );

    let refused = |args: &[&str]| {
        let output = outside(args);
        assert!(!output.status.success(), "{args:?}: {}", printed(&output));
    };
    refused(&["ci", "rerun", "--repo", "repo"]);
    refused(&["issue", "close", "40", "--repo", "elsewhere"]);
    assert!(writes(&fixture).is_empty());
    let listed = scoped(&fixture, &["issue", "ls", "flaky", "--repo", "repo"]);
    assert_eq!(listed[0]["url"], format!("{}/issues/40", fixture.web));

    let listed = read(&["issue", "ls", "flaky", "--repo", "./repo"]);
    assert_eq!(listed[0]["url"], url, "{listed}");
    let other = repository_with(fixture.root.path(), "other", &[("tracked", "other\n")]);
    fixture.ok(&["repo", "add", other.to_str().unwrap(), "--name", "repo"]);
    refused(&["issue", "close", "40", "--repo", "repo"]);
}

#[test]
fn checkout_merges_go_out_without_the_agent_account() {
    let fixture = Fixture::new(Forge::Forgejo, "");
    let endpoint = "repos/team/project/pulls/8";
    fixture.respond(json!({
        format!("GET {endpoint}"): {"body": pull(8, "open", "Fix", &[])},
        format!("POST {endpoint}/merge"): {"body": {}},
    }));
    let repository = fixture.space(&fixture.id("topic"))["repository_id"].clone();
    let merged = fixture.request(json!({"item_action": {"checkout": repository, "kind": "pr",
        "item": "8", "action": {"action": "merge", "method": "rebase", "delete_branch": false}}}));
    assert_eq!(merged["type"], "pull_merge", "{merged}");
    assert_eq!(writes(&fixture)[0][0], format!("POST {endpoint}/merge"));
}

#[test]
fn approving_a_proposal_warns_about_the_repository_conventions() {
    let fixture = Fixture::new(
        Forge::GitHub,
        "[permissions]\nissue_open = 'propose'\n[issue]\nrequired_labels = ['type/']\n",
    );
    fixture.respond(json!({
        "POST repos/team/project/issues": {"status": 201, "body": {"number": 40}},
        "GET repos/team/project/issues/40": {"body": {"number": 40, "title": "Flaky",
            "state": "open", "labels": []}},
    }));
    let open = ["issue", "open", "--title", "Flaky", "--label", "type/bug"];
    let id = scoped(&fixture, &open)["proposed"]["selector"]
        .as_str()
        .unwrap()
        .to_owned();
    let approved = fixture.ok(&["approvals", "--approve", &id]);
    assert!(
        approved["warnings"][0].as_str().unwrap().contains("type/"),
        "{approved}"
    );
}

#[test]
fn issues_for_other_repositories_wait_for_approval_unless_settings_say_otherwise() {
    let fixture = Fixture::new(Forge::GitHub, "[issue]\nrequired_labels = ['type/']\n");
    fixture.respond(json!({
        "POST repos/team/tool/issues": {"status": 201, "body": {"number": 5}},
        "GET repos/team/tool/issues/5": {"body": {"number": 5, "title": "Wrong finding",
            "state": "open", "labels": [{"name": "bug"}]}},
    }));
    let open = [
        "issue",
        "open",
        "--repo",
        "team/tool",
        "--title",
        "Wrong finding",
        "--label",
        "bug",
    ];
    let proposed = scoped(&fixture, &open)["proposed"].clone();
    assert_eq!(
        proposed["specification"]["repository"],
        "https://github.com/team/tool"
    );
    let by_url = [
        &["issue", "open", "--repo", "git@github.com:team/tool.git"][..],
        &open[4..],
    ]
    .concat();
    assert_eq!(
        scoped(&fixture, &by_url)["proposed"]["selector"],
        proposed["selector"]
    );
    assert!(writes(&fixture).is_empty());

    let shoal = support::shoal_binary();
    let exec = ["run", "--workspace", &fixture.id("topic"), "--", shoal];
    let linked = fixture.run(&[&exec[..], &open, &["--link"]].concat());
    assert!(!linked.status.success(), "{}", printed(&linked));

    let id = proposed["selector"].as_str().unwrap().to_owned();
    let approved = fixture.ok(&["approvals", "--approve", &id]);
    let url = "https://github.com/team/tool/issues/5";
    assert_eq!(approved["url"], url);
    assert_eq!(
        writes(&fixture),
        [json!(["POST repos/team/tool/issues",
            {"title": "Wrong finding", "body": "", "labels": ["bug"]}])]
    );
    assert_eq!(
        fixture.space(&fixture.id("topic"))["links"]["opened"],
        json!([{"kind": "issue", "url": url, "title": "Wrong finding"}])
    );
    let told = messages(&fixture);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains(&id) && told[0].contains("in https://github.com/team/tool"),
        "{told:?}"
    );
    assert!(told[0].ends_with(&format!("{url} was opened.")), "{told:?}");

    let repo = fixture.repo.to_str().unwrap();
    fixture.ok(&[
        "config",
        "set",
        "permissions.issue_other_repositories",
        "deny",
        "--repo",
        repo,
    ]);
    let denied = fixture.run(&[&exec[..], &open].concat());
    assert!(!denied.status.success(), "{}", printed(&denied));
    assert!(writes(&fixture).is_empty());
    let direct = fixture.ok(&[&open[..], &["--space", &fixture.id("topic")]].concat());
    assert_eq!(direct["url"], url);
}

#[test]
fn agents_open_issues_directly_on_another_forge_when_allowed() {
    let fixture = Fixture::new(
        Forge::Forgejo,
        "[permissions]\nissue_other_repositories = 'direct'\n\
         [machine.forges.\"github.com\"]\nuser_token = \"usertoken\"\n\
         agent_token = { same_as = \"user_token\" }\n",
    );
    fixture.respond(json!({
        "POST repos/them/tool/issues": {"status": 201, "body": {"number": 5}},
        "GET repos/them/tool/issues/5": {"body": {"number": 5, "title": "Crash",
            "state": "open", "labels": []}},
        "GET repos/them/tool/labels?per_page=100&page=1": {"body": [{"name": "bug"}]},
    }));
    let open = [
        "issue",
        "open",
        "--repo",
        "https://github.com/them/tool",
        "--title",
        "Crash",
    ];
    let opened = scoped(&fixture, &open);
    let url = "https://github.com/them/tool/issues/5";
    assert_eq!(opened["url"], url);
    assert_eq!(opened["created"], true);
    assert_eq!(opened["linked"], false);
    assert!(opened.get("warnings").is_none(), "{opened}");
    assert_eq!(
        writes(&fixture),
        [json!(["POST repos/them/tool/issues", {"title": "Crash", "body": "", "labels": []}])]
    );
    assert_eq!(
        fixture.space(&fixture.id("topic"))["links"]["opened"],
        json!([{"kind": "issue", "url": url, "title": "Crash"}])
    );
}

#[test]
fn api_requests_reach_any_path_and_agents_only_read() {
    let fixture = Fixture::new(Forge::Forgejo, AGENT_TOKEN);
    let branches: Vec<Value> = (0..400)
        .map(|n| json!({"name": format!("b{n}"), "commit": {"message": "\"x\"".repeat(100)}}))
        .collect();
    fixture.respond(json!({
        "GET repos/team/project/branches?limit=400&page=1": {"body": branches},
        "PATCH repos/team/project": {"body": {"description": "new"}},
    }));
    // Forgejo applies `limit` only with `page`, so a read that sets only a
    // limit asks for the first page.
    let path = "/repos/{owner}/{repo}/branches?limit=400";
    let listed = fixture.ok_in_topic(&["forge", "api", path]);
    assert_eq!(listed, json!(branches));
    let body = fixture.root.path().join("body.json");
    fs::write(&body, r#"{"description": "new"}"#).unwrap();
    let body = body.to_str().unwrap();
    let edited = fixture.ok_in_topic(&[
        "forge",
        "api",
        "repos/{owner}/{repo}",
        "-X",
        "patch",
        "--input",
        body,
    ]);
    assert_eq!(edited, json!({"description": "new"}));
    let read = "GET repos/team/project/branches?limit=400&page=1";
    assert_eq!(
        fixture.requests(),
        [
            json!([read, null, "token usertoken"]),
            json!(["PATCH repos/team/project", {"description": "new"}, "token usertoken"]),
        ]
    );

    let output = fixture
        .command()
        .current_dir(fixture.root.path())
        .args(["forge", "api", "repos/..%2f..%2fuser"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("`..`"), "{stderr}");

    fixture.respond(json!({"GET repos/team/tool": {"body": {"name": "tool"}}}));
    let other = [
        "forge",
        "api",
        "repos/{owner}/{repo}",
        "--repo",
        "team/tool",
    ];
    assert_eq!(fixture.ok_in_topic(&other), json!({"name": "tool"}));
    assert_eq!(
        fixture.requests(),
        [json!(["GET repos/team/tool", null, "token usertoken"])]
    );

    fixture.respond(json!({"GET repos/team/project/%7Ba,b%7D[1-2]": {"body": {"one": true}}}));
    let globbed = fixture.ok_in_topic(&["forge", "api", "repos/{owner}/{repo}/{a,b}[1-2]"]);
    assert_eq!(globbed, json!({"one": true}));
    assert_eq!(
        fixture.requests(),
        [json!([
            "GET repos/team/project/%7Ba,b%7D[1-2]",
            null,
            "token usertoken"
        ])]
    );
    fixture.respond(json!({
        "GET repos/team/project/branches?limit=400&page=1": {"body": branches},
    }));

    assert_eq!(scoped(&fixture, &["forge", "api", path]), json!(branches));
    assert_eq!(
        fixture.requests(),
        [json!([read, null, "token agenttoken"])]
    );
    let shoal = support::shoal_binary();
    let output = fixture.run(&[
        "run",
        "--workspace",
        &fixture.id("topic"),
        "--",
        shoal,
        "forge",
        "api",
        "repos/{owner}/{repo}",
        "--input",
        body,
    ]);
    assert!(!output.status.success(), "{}", printed(&output));
    assert!(fixture.requests().is_empty());
}

#[test]
fn downloads_read_files_on_the_forge_with_its_login() {
    let fixture = Fixture::new(Forge::Forgejo, AGENT_TOKEN);
    let origin = fixture.web.strip_suffix("/team/project").unwrap();
    fixture.respond(json!({
        "GET /attachments/a1": {"body": "PNG", "headers": {"Content-Type": "image/png"}},
    }));
    let url = format!("{origin}/attachments/a1");
    let saved = fixture.root.path().join("shot.png");
    let saved_arg = saved.to_str().unwrap();
    let written = fixture.ok_in_topic(&["forge", "download", &url, "--output", saved_arg]);
    assert_eq!(
        written,
        json!({"path": saved, "bytes": 3, "content_type": "image/png"})
    );
    assert_eq!(fs::read(&saved).unwrap(), b"PNG");
    let output = fixture.run_in_topic(&["forge", "download", &url, "-o", "-"]);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(output.stdout, b"PNG");
    scoped(&fixture, &["forge", "download", &url, "-o", saved_arg]);
    let in_checkout = fixture
        .command()
        .current_dir(&fixture.repo)
        .args(["forge", "download", &url, "-o", saved_arg])
        .output()
        .unwrap();
    assert!(in_checkout.status.success(), "{}", printed(&in_checkout));
    assert_eq!(
        fixture.requests(),
        [
            json!(["GET /attachments/a1", null, "token usertoken"]),
            json!(["GET /attachments/a1", null, "token usertoken"]),
            json!(["GET /attachments/a1", null, "token agenttoken"]),
            json!(["GET /attachments/a1", null, "token usertoken"]),
        ]
    );

    let output = fixture
        .command()
        .current_dir(fixture.root.path())
        .args(["forge", "download", "not-a-url", "-o", saved_arg])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("HTTP"), "{stderr}");

    let output = fixture.run_in_topic(&[
        "forge",
        "download",
        "https://example.com/shot.png",
        "-o",
        saved_arg,
    ]);
    assert!(!output.status.success(), "{}", printed(&output));
    assert!(fixture.requests().is_empty());
}

#[test]
fn gitlab_downloads_read_an_upload_from_its_api_route() {
    let config = "[machine.forges.\"gitlab.com\"]\nagent_token = \"agenttoken\"\n";
    let fixture = Fixture::new(Forge::GitHub, config);
    let root = fixture.root.path();
    git(
        &fixture.repo,
        &[
            "remote",
            "set-url",
            "origin",
            "git@gitlab.com:team/project.git",
        ],
    );
    let endpoint = "projects/team%2Fproject/uploads/0123abcd/shot.png";
    fixture.respond(json!({
        format!("GET {endpoint}"): {"body": "PNG", "headers": {"Content-Type": "image/png"}},
    }));
    let url = "https://gitlab.com/team/project/uploads/0123abcd/shot.png";
    let saved = root.join("shot.png");
    let saved_arg = saved.to_str().unwrap();
    let written = scoped(&fixture, &["forge", "download", url, "-o", saved_arg]);
    assert_eq!(
        written,
        json!({"path": saved, "bytes": 3, "content_type": "image/png"})
    );
    assert_eq!(fs::read(&saved).unwrap(), b"PNG");
    let requests: Vec<_> = fixture
        .requests()
        .into_iter()
        .map(|request| (request[0].clone(), request[2].clone()))
        .collect();
    assert_eq!(
        requests,
        [(json!(format!("GET {endpoint}")), json!("Bearer agenttoken"))]
    );
}

#[test]
fn the_git_credential_helper_answers_scoped_processes_with_the_agent_token() {
    let broken = "[machine.forges.\"broken.example\"]\ntype = \"forgejo\"\nagent_token = { cmd = [\"false\"] }\n";
    let fixture = Fixture::new(Forge::GitHub, &format!("{AGENT_TOKEN}{broken}"));
    let exported = fixture.ok(&["internal", "env", &fixture.id("topic")]);
    let scope = exported["SHOAL_SCOPE_TOKEN"].as_str().unwrap();
    let fill = |scope: Option<&str>, protocol: &str, host: &str| {
        let mut command = fixture.command();
        command.args(["internal", "git-credential", "get"]);
        if let Some(scope) = scope {
            command.env("SHOAL_SCOPE_TOKEN", scope);
        }
        let mut child = command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let request = format!("protocol={protocol}\nhost={host}\n\n");
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), request.as_bytes()).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        String::from_utf8(output.stdout).unwrap()
    };

    assert_eq!(
        fill(Some(scope), "https", "github.com"),
        "username=x-access-token\npassword=agenttoken\n"
    );
    assert_eq!(fill(None, "https", "github.com"), "");
    assert_eq!(fill(Some(scope), "http", "github.com"), "");
    assert_eq!(fill(Some(scope), "https", "broken.example"), "quit=true\n");
}
