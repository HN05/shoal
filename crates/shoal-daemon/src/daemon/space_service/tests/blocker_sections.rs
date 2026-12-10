//! A workspace's blockers that no dependency records, listed in the
//! "Blocked by" section of its assigned issue on a Forgejo whose
//! repository has dependencies turned off, and in the "Blocks" section of
//! the blocking issue: written as they are added, removed as they go, and
//! lifted when someone deletes their line.
use crate::daemon::scope::Caller;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use shoal_daemon_base::blockers::{Lookup, Lookups};
use shoal_protocol::progress::{Blocker, ProgressChange, Recording, SectionState};
use shoal_protocol::space_names::SpaceSelector;

use crate::daemon::{
    Manager,
    test_support::{configure, git, manager, repository},
};
use crate::forge::items::{
    dependency::{BlockerChange, BlockerChanges, Unrecordable},
    link::LinkKind,
    reference::ItemInput,
};
use crate::model::{Relation, Workspace};
use crate::state::BlockerKind;
use shoal_protocol::protocol::{ItemContext, RepoTarget};

/// The body of each issue, by its number.
type Bodies = Arc<Mutex<HashMap<u64, String>>>;

struct Forge {
    _root: tempfile::TempDir,
    manager: Arc<Manager>,
    workspace: Workspace,
    url: String,
    bodies: Bodies,
    _server: shoal_forge::test_support::Server,
}

impl Forge {
    /// A workspace assigned issue 42 of a Forgejo repository without
    /// dependencies, whose issues' bodies start as "Intro".
    async fn new() -> Self {
        let (root, manager) = manager().await;
        let bodies = Bodies::default();
        let server = server(bodies.clone());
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

    async fn change(&self, change: ProgressChange) -> Option<Recording> {
        let progress = (self.manager.spaces)
            .set_progress(&*self.manager, &self.selector(), change)
            .await
            .unwrap();
        let blockers = progress.into_iter().flat_map(|progress| progress.blockers);
        blockers.last().and_then(|blocker| blocker.recorded)
    }

    async fn block(&self, blocker: Blocker) -> Option<Recording> {
        let change = ProgressChange::AddBlocker {
            blocker,
            step: None,
            reason: "Needs the API".into(),
            issue: None,
        };
        self.change(change).await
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
/// keeps each issue's body as its edits leave it. Every issue is open but
/// [`CLOSED`], and it has no PRs.
fn server(bodies: Bodies) -> shoal_forge::test_support::Server {
    shoal_forge::test_support::Server::start(move |request| {
        let (method, path) = request.line.split_once(' ').unwrap_or_default();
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

fn listed(forge: &Forge, state: SectionState) -> Option<Recording> {
    Some(Recording::Section {
        issue: forge.issue(42).parse().unwrap(),
        state,
    })
}

#[tokio::test]
async fn an_issue_blocker_the_forge_refuses_shows_on_both_issues_until_it_goes() {
    let forge = Forge::new().await;
    let blocker = || Blocker::Issue(ItemInput::Number(12));
    let recorded = forge.block(blocker()).await;
    assert_eq!(recorded, listed(&forge, SectionState::Listing));
    forge.write_sections().await;
    let line = format!("- {}: Needs the API", forge.issue(12));
    let assigned = forge.body(42);
    assert!(
        assigned.starts_with("Intro\n\n<!-- shoal:blocked-by -->") && assigned.contains(&line),
        "{assigned}"
    );
    let blocking = forge.body(12);
    assert!(
        blocking.contains("<!-- shoal:blocks -->") && blocking.contains(&forge.issue(42)),
        "{blocking}"
    );
    let progress = (forge.manager.spaces.space_progress(&forge.selector()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        progress.blockers[0].recorded,
        listed(&forge, SectionState::Listed)
    );
    let removed = ProgressChange::RemoveBlocker {
        blocker: blocker(),
        step: None,
    };
    forge.change(removed).await;
    forge.write_sections().await;
    assert_eq!(forge.body(42), "Intro");
    assert_eq!(forge.body(12), "Intro");
}

#[tokio::test]
async fn deleting_a_line_lifts_its_blocker_and_leaves_the_others() {
    let forge = Forge::new().await;
    let run = format!("{}/actions/runs/9", forge.url);
    forge.block(Blocker::Issue(ItemInput::Number(12))).await;
    let recorded = (forge.block(Blocker::CiRun(run.parse().unwrap()))).await;
    assert_eq!(recorded, listed(&forge, SectionState::Listing));
    forge.write_sections().await;
    let line = format!("- {}: Needs the API\n", forge.issue(12));
    let edited = forge.body(42).replace(&line, "");
    forge.bodies.lock().unwrap().insert(42, edited);
    let open = |kind, target: String| ((kind, target), Lookup::Open);
    let lookups: Lookups = [
        open(BlockerKind::Issue, forge.issue(12)),
        open(BlockerKind::CiRun, run.clone()),
    ]
    .into_iter()
    .collect();
    let cleared = (forge.manager.spaces)
        .clear_progress_blockers(&*forge.manager, &lookups)
        .await
        .unwrap();
    let how: Vec<_> = (cleared.iter())
        .flat_map(|cleared| &cleared.cleared)
        .map(|event| (event.blocker.target.clone(), event.cleared.clone().unwrap()))
        .collect();
    assert_eq!(how.len(), 1, "{how:?}");
    assert_eq!(how[0].0, forge.issue(12));
    assert!(how[0].1.contains("deleted"), "{}", how[0].1);
    forge.write_sections().await;
    let assigned = forge.body(42);
    assert!(assigned.contains(&run), "{assigned}");
    assert_eq!(forge.body(12), "Intro");
}

#[tokio::test]
async fn an_issue_s_own_line_stays_once_the_space_blocker_goes() {
    let forge = Forge::new().await;
    let blocker = || Blocker::Issue(ItemInput::Number(12));
    forge.block(blocker()).await;
    let line = BlockerChange::Line {
        reason: Unrecordable::Disabled,
    };
    assert_eq!(forge.edit_blockers(&[12], &[]).await, [line]);
    let removed = ProgressChange::RemoveBlocker {
        blocker: blocker(),
        step: None,
    };
    forge.change(removed).await;
    forge.write_sections().await;
    let assigned = forge.body(42);
    let own = format!("- {}\n", forge.issue(12));
    assert!(assigned.contains(&own), "{assigned}");
    assert!(
        forge.body(12).contains(&forge.issue(42)),
        "{}",
        forge.body(12)
    );
    let gone = BlockerChange::Removed {
        dependency: false,
        line: true,
    };
    assert_eq!(forge.edit_blockers(&[], &[12]).await, [gone]);
    forge.write_sections().await;
    assert_eq!(forge.body(42), "Intro");
    assert_eq!(forge.body(12), "Intro");
}

#[tokio::test]
async fn removing_an_issue_s_blocker_lifts_the_space_blocker_it_records() {
    let forge = Forge::new().await;
    forge.block(Blocker::Issue(ItemInput::Number(12))).await;
    forge.write_sections().await;
    let gone = BlockerChange::Removed {
        dependency: false,
        line: true,
    };
    assert_eq!(forge.edit_blockers(&[], &[12]).await, [gone]);
    let progress = (forge.manager.spaces.space_progress(&forge.selector()))
        .await
        .unwrap();
    let blockers = progress
        .map(|progress| progress.blockers)
        .unwrap_or_default();
    assert!(blockers.is_empty(), "{blockers:?}");
    forge.write_sections().await;
    assert_eq!(forge.body(42), "Intro");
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
