//! An issue's blockers that no dependency records, listed in the "Blocked
//! by" section of the issue on a Forgejo whose repository has dependencies
//! turned off, and in the "Blocks" section of the blocking issue: written
//! as they are added, removed as they go, and dropped when someone deletes
//! their line. A workspace's own blockers write nothing there.
use crate::daemon::scope::Caller;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use shoal_daemon_base::blockers::Lookups;
use shoal_protocol::progress::{Blocker, ProgressChange};
use shoal_protocol::space_names::SpaceSelector;

use crate::daemon::{
    Manager,
    test_support::{configure, git, manager, repository},
};
use crate::forge::items::{
    dependency::{BlockerChange, BlockerChanges},
    link::LinkKind,
    reference::ItemInput,
};
use crate::model::{Relation, Workspace};
use shoal_protocol::protocol::{ItemContext, RepoTarget};

/// The body of each issue, by its number.
type Bodies = Arc<Mutex<HashMap<u64, String>>>;

/// The request line of each request that would change the forge.
type Changes = Arc<Mutex<Vec<String>>>;

struct Forge {
    _root: tempfile::TempDir,
    manager: Arc<Manager>,
    workspace: Workspace,
    url: String,
    bodies: Bodies,
    changes: Changes,
    _server: shoal_forge::test_support::Server,
}

impl Forge {
    /// A workspace assigned issue 42 of a Forgejo repository without
    /// dependencies, whose issues' bodies start as "Intro".
    async fn new() -> Self {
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

    fn issue(&self, number: u64) -> String {
        format!("{}/issues/{number}", self.url)
    }

    fn selector(&self) -> SpaceSelector {
        SpaceSelector::id(&self.workspace.id)
    }

    fn body(&self, number: u64) -> String {
        let bodies = self.bodies.lock().unwrap();
        bodies
            .get(&number)
            .cloned()
            .unwrap_or_else(|| "Intro".into())
    }

    async fn block(&self, blocker: Blocker) {
        let change = ProgressChange::AddBlocker {
            blocker,
            step: None,
            reason: "Needs the API".into(),
        };
        (self.manager.spaces)
            .set_progress(&*self.manager, &self.selector(), change)
            .await
            .unwrap();
    }

    /// The targets of the workspace's own blockers.
    async fn blockers(&self) -> Vec<String> {
        let progress = (self.manager.spaces.space_progress(&self.selector()))
            .await
            .unwrap();
        (progress.into_iter())
            .flat_map(|progress| progress.blockers)
            .map(|blocker| blocker.target)
            .collect()
    }

    /// Have the workspace add and remove blockers of its issue 42, by
    /// number, as `shoal issue edit` does.
    async fn edit_blockers(&self, add: &[u64], remove: &[u64]) -> Vec<BlockerChange> {
        let inputs = |numbers: &[u64]| numbers.iter().map(|n| ItemInput::Number(*n)).collect();
        let changes = BlockerChanges {
            add: inputs(add),
            remove: inputs(remove),
        };
        let target = RepoTarget::from(ItemContext::space(self.selector()));
        let item = Some(ItemInput::Number(42));
        let edited = (self.manager)
            .edit_issue_blockers(&target, item, &changes, Caller::root())
            .await
            .unwrap();
        edited
            .blockers
            .into_iter()
            .map(|blocker| blocker.change)
            .collect()
    }

    /// Write the sections of every queued item, as the writer does.
    async fn write_sections(&self) {
        let spaces = &self.manager.spaces;
        for item in spaces.queued_sections() {
            (spaces.write_item_sections(&*self.manager, &item))
                .await
                .unwrap();
        }
    }
}

/// The one closed issue of the fake forge.
const CLOSED: u64 = 77;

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

#[tokio::test]
async fn a_space_s_blockers_change_nothing_on_the_forge() {
    let forge = Forge::new().await;
    forge.changes.lock().unwrap().clear();
    let run = format!("{}/actions/runs/9", forge.url);
    forge.block(Blocker::Issue(ItemInput::Number(12))).await;
    forge.block(Blocker::CiRun(run.parse().unwrap())).await;
    forge.write_sections().await;
    assert_eq!(forge.blockers().await, [forge.issue(12), run]);
    let changes = forge.changes.lock().unwrap().clone();
    assert!(changes.is_empty(), "{changes:?}");
    assert_eq!(forge.body(42), "Intro");
    assert_eq!(forge.body(12), "Intro");
}

#[tokio::test]
async fn removing_an_issue_s_blocker_leaves_the_space_s_blocker_on_it() {
    let forge = Forge::new().await;
    forge.edit_blockers(&[12], &[]).await;
    forge.block(Blocker::Issue(ItemInput::Number(12))).await;
    forge.write_sections().await;
    let gone = BlockerChange::Removed {
        dependency: false,
        line: true,
    };
    assert_eq!(forge.edit_blockers(&[], &[12]).await, [gone]);
    assert_eq!(forge.blockers().await, [forge.issue(12)]);
    forge.write_sections().await;
    assert_eq!(forge.body(42), "Intro");
    assert_eq!(forge.body(12), "Intro");
}

#[tokio::test]
async fn deleting_an_issue_s_own_line_drops_it() {
    let forge = Forge::new().await;
    forge.edit_blockers(&[12], &[]).await;
    forge.write_sections().await;
    let line = format!("- {}\n", forge.issue(12));
    let edited = forge.body(42).replace(&line, "");
    forge.bodies.lock().unwrap().insert(42, edited);
    (forge.manager.spaces)
        .clear_progress_blockers(&*forge.manager, &Lookups::new())
        .await
        .unwrap();
    forge.write_sections().await;
    assert_eq!(forge.body(42), "Intro");
    assert_eq!(forge.body(12), "Intro");
}

#[tokio::test]
async fn a_launch_waits_for_the_open_items_the_section_lists_that_it_can_read() {
    let forge = Forge::new().await;
    forge.edit_blockers(&[12], &[]).await;
    forge.write_sections().await;
    let line = format!("- {}\n", forge.issue(12));
    let lines = format!(
        "{line}- {}: done\n- {}/pulls/5: gone\n",
        forge.issue(CLOSED),
        forge.url
    );
    let edited = forge.body(42).replace(&line, &lines);
    forge.bodies.lock().unwrap().insert(42, edited);
    let issue = forge.issue(42).parse().unwrap();
    let blocking = (forge.manager.spaces.section_blockers(&issue))
        .await
        .unwrap();
    let blocking: Vec<_> = blocking.iter().map(|item| item.url()).collect();
    assert_eq!(blocking, [forge.issue(12)]);
}

#[tokio::test]
async fn removing_a_line_the_space_did_not_write_keeps_the_section_s_others() {
    let forge = Forge::new().await;
    forge.edit_blockers(&[12], &[]).await;
    forge.write_sections().await;
    let line = format!("- {}\n", forge.issue(12));
    let by_hand = format!("- {}: by hand\n", forge.issue(13));
    let kept = format!("- {}: by hand too\n", forge.issue(14));
    let edited = (forge.body(42)).replace(&line, &format!("{line}{by_hand}{kept}"));
    forge.bodies.lock().unwrap().insert(42, edited);
    let gone = BlockerChange::Removed {
        dependency: false,
        line: true,
    };
    assert_eq!(forge.edit_blockers(&[], &[13]).await, [gone]);
    forge.write_sections().await;
    let assigned = forge.body(42);
    assert!(assigned.contains(&format!("{line}{kept}")), "{assigned}");
    assert!(!assigned.contains(&by_hand), "{assigned}");
}
