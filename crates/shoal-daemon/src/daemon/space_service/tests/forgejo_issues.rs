//! A workspace assigned issue 42 of a fake Forgejo repository without
//! issue dependencies, which keeps each issue's body as edits leave it.
use crate::daemon::scope::Caller;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use shoal_protocol::space_names::SpaceSelector;

use crate::daemon::{
    Manager,
    test_support::{configure, git, manager, repository},
};
use crate::forge::items::{link::LinkKind, reference::ItemInput};
use crate::model::{Relation, Workspace};

/// The body of each issue, by its number.
pub(super) type Bodies = Arc<Mutex<HashMap<u64, String>>>;

/// The request line of each request that would change the forge.
pub(super) type Changes = Arc<Mutex<Vec<String>>>;

pub(super) struct Forge {
    pub(super) _root: tempfile::TempDir,
    pub(super) manager: Arc<Manager>,
    pub(super) workspace: Workspace,
    pub(super) url: String,
    pub(super) bodies: Bodies,
    pub(super) changes: Changes,
    pub(super) _server: shoal_forge::test_support::Server,
}

impl Forge {
    /// A workspace assigned issue 42 of a Forgejo repository without
    /// dependencies, whose issues' bodies start as "Intro".
    pub(super) async fn new() -> Self {
        let (root, manager) = manager().await;
        let bodies = Bodies::default();
        let changes = Changes::default();
        let server = server(bodies.clone(), changes.clone());
        let host = server.host.clone();
        configure(
            &manager,
            &format!(
                "[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n\
                 agent_token = {{ same_as = \"user_token\" }}\n"
            ),
        )
        .await;
        let url = format!("http://{host}/team/repo");
        let checkout = repository(root.path(), "repo");
        git(&checkout, &["remote", "add", "origin", &url]);
        let path = checkout.to_str().unwrap().into();
        let repo = (manager.repositories.register(path, None, None))
            .await
            .unwrap();
        let base = Some("main".to_owned());
        let workspace = (manager.create_workspace(&repo.id, "fix".into(), base, None, None))
            .await
            .unwrap();
        let forge = Self {
            _root: root,
            manager,
            workspace,
            url,
            bodies,
            changes,
            _server: server,
        };
        let issue = ItemInput::Url(forge.issue(42).parse().unwrap());
        (forge.manager.links)
            .link_item(
                &*forge.manager,
                &forge.selector(),
                LinkKind::Issue,
                &issue,
                Relation::Assigned,
                None,
                shoal_protocol::links::issue::Claim::Shared,
                Caller::root(),
            )
            .await
            .unwrap();
        forge
    }

    pub(super) fn issue(&self, number: u64) -> String {
        format!("{}/issues/{number}", self.url)
    }

    pub(super) fn selector(&self) -> SpaceSelector {
        SpaceSelector::id(&self.workspace.id)
    }

    pub(super) fn body(&self, number: u64) -> String {
        let bodies = self.bodies.lock().unwrap();
        bodies
            .get(&number)
            .cloned()
            .unwrap_or_else(|| "Intro".into())
    }
}

/// The one closed issue of the fake forge.
pub(super) const CLOSED: u64 = 77;

/// A Forgejo for `team/repo`, with issue dependencies turned off, that
/// keeps each issue's body as its edits leave it, and each request that
/// would change anything in `changes`. Every issue is open but [`CLOSED`],
/// and it has no PRs.
fn server(bodies: Bodies, changes: Changes) -> shoal_forge::test_support::Server {
    shoal_forge::test_support::Server::start(move |request| {
        let (method, path) = request.line.split_once(' ').unwrap_or_default();
        if method != "GET" {
            changes.lock().unwrap().push(request.line.clone());
        }
        let path = path.split_once('?').map_or(path, |(path, _)| path);
        let host = request.header("Host").unwrap_or_default().to_owned();
        let issue = |number: u64, body: String| {
            serde_json::json!({
                "number": number, "title": format!("Issue {number}"),
                "state": if number == CLOSED { "closed" } else { "open" },
                "html_url": format!("http://{host}/team/repo/issues/{number}"), "labels": [],
                "repository": {"full_name": "team/repo"}, "assignees": [], "body": body,
            })
        };
        let body_of = |number: u64| {
            let bodies = bodies.lock().unwrap();
            bodies
                .get(&number)
                .cloned()
                .unwrap_or_else(|| "Intro".into())
        };
        let item = path.strip_prefix("/api/v1/repos/team/repo");
        let number = |item: &str| item.strip_prefix("/issues/")?.parse::<u64>().ok();
        let body = match (method, item) {
            ("GET", Some("")) => serde_json::json!({"has_issues": true,
                "internal_tracker": {"enable_issue_dependencies": false}}),
            ("GET", Some(item)) => match number(item) {
                Some(number) => issue(number, body_of(number)),
                None => return (404, Vec::new(), Vec::new()),
            },
            ("PATCH", Some(item)) => match number(item) {
                Some(number) => {
                    let edit: serde_json::Value = serde_json::from_str(&request.body).unwrap();
                    let body = edit["body"].as_str().unwrap().to_owned();
                    bodies.lock().unwrap().insert(number, body.clone());
                    issue(number, body)
                }
                None => return (404, Vec::new(), Vec::new()),
            },
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    })
}
