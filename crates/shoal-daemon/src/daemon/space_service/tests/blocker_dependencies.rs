//! A workspace's issue and PR blockers recorded as "blocked by"
//! dependencies of its assigned issue on Forgejo: written as they are
//! added, removed as they go, and lifted when someone removes them on the
//! forge.
use crate::daemon::scope::Caller;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use shoal_daemon_base::blockers::{Lookup, Lookups};
use shoal_protocol::assignments::Done;
use shoal_protocol::progress::{Blocker, DependencyState, ProgressChange, Recording};
use shoal_protocol::space_names::SpaceSelector;

use crate::daemon::{
    Manager,
    test_support::{configure, git, manager, repository},
    workspace_files::Attacher,
};
use crate::forge::items::{link::LinkKind, reference::ItemInput};
use crate::model::{Relation, Repository, Workspace};
use crate::state::BlockerKind;

/// The numbers of the issues Forgejo records as blocking issue 42.
type Recorded = Arc<Mutex<BTreeSet<u64>>>;

/// A workspace assigned issue 42 of a Forgejo repository whose stand-in
/// keeps issue 42's dependencies.
struct Forge {
    _root: tempfile::TempDir,
    manager: Arc<Manager>,
    workspace: Workspace,
    repo: Repository,
    url: String,
    recorded: Recorded,
    /// Whether the forge records a dependency but loses its answer, as a
    /// crash after the request does.
    answers_lost: Arc<AtomicBool>,
    _server: shoal_forge::test_support::Server,
}

impl Forge {
    async fn new(assigned: &[u64]) -> Self {
        let (root, manager) = manager().await;
        let recorded = Recorded::default();
        let answers_lost = Arc::<AtomicBool>::default();
        let server = server(recorded.clone(), answers_lost.clone());
        let host = server.host.clone();
        crate::forge::hosts::learn(&host, crate::forge::backends::ForgeKind::Forgejo);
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
            repo,
            url,
            recorded,
            answers_lost,
            _server: server,
        };
        for number in assigned {
            forge.assign(*number).await;
        }
        forge
    }

    fn issue(&self, number: u64) -> String {
        format!("{}/issues/{number}", self.url)
    }

    fn selector(&self) -> SpaceSelector {
        SpaceSelector::id(&self.workspace.id)
    }

    async fn assign(&self, number: u64) {
        self.assign_in(&self.selector(), number).await;
    }

    /// Assign issue `number` to `space` too, beside any other workspace
    /// that works it.
    async fn assign_in(&self, space: &SpaceSelector, number: u64) {
        let issue = ItemInput::Url(self.issue(number).parse().unwrap());
        (self.manager.links)
            .link_item(
                &*self.manager,
                space,
                LinkKind::Issue,
                &issue,
                Relation::Assigned,
                None,
                shoal_protocol::links::issue::Claim::Shared,
                Caller::root(),
            )
            .await
            .unwrap();
    }

    async fn block(&self, number: u64, chosen: Option<u64>) -> anyhow::Result<Option<Recording>> {
        self.block_in(&self.selector(), number, chosen).await
    }

    async fn block_in(
        &self,
        space: &SpaceSelector,
        number: u64,
        chosen: Option<u64>,
    ) -> anyhow::Result<Option<Recording>> {
        let change = ProgressChange::AddBlocker {
            blocker: Blocker::Issue(ItemInput::Number(number)),
            step: None,
            reason: "Needs the API".into(),
            issue: chosen.map(ItemInput::Number),
        };
        let progress = (self.manager.spaces)
            .set_progress(&*self.manager, space, change)
            .await?
            .unwrap();
        let blocker = (progress.blockers.iter())
            .find(|blocker| blocker.target == self.issue(number))
            .unwrap();
        Ok(blocker.recorded.clone())
    }

    async fn unblock(&self, number: u64) {
        self.unblock_in(&self.selector(), number).await;
    }

    async fn unblock_in(&self, space: &SpaceSelector, number: u64) {
        let change = ProgressChange::RemoveBlocker {
            blocker: Blocker::Issue(ItemInput::Number(number)),
            step: None,
        };
        (self.manager.spaces)
            .set_progress(&*self.manager, space, change)
            .await
            .unwrap();
    }

    /// Another workspace of the repository, assigned issue 42 too.
    async fn sibling(&self) -> SpaceSelector {
        let base = Some("main".to_owned());
        let workspace = (self.manager)
            .create_workspace(&self.repo.id, "api".into(), base, None, None)
            .await
            .unwrap();
        let selector = SpaceSelector::id(&workspace.id);
        self.assign_in(&selector, 42).await;
        selector
    }

    fn recorded(&self) -> BTreeSet<u64> {
        self.recorded.lock().unwrap().clone()
    }

    async fn blockers(&self) -> Vec<String> {
        let progress = (self.manager.spaces.space_progress(&self.selector()))
            .await
            .unwrap();
        (progress.into_iter())
            .flat_map(|progress| progress.blockers)
            .map(|blocker| blocker.target)
            .collect()
    }
}

/// A Forgejo forge for `team/repo` whose issue 42 is blocked by the issues
/// `recorded` holds, which its dependency requests change. While
/// `answers_lost`, it records an added dependency but answers with a
/// failure.
fn server(recorded: Recorded, answers_lost: Arc<AtomicBool>) -> shoal_forge::test_support::Server {
    shoal_forge::test_support::Server::start(move |request| {
        let (method, path) = request.line.split_once(' ').unwrap_or_default();
        let path = path.split_once('?').map_or(path, |(path, _)| path);
        let host = request.header("Host").unwrap_or_default().to_owned();
        let issue = |number: u64| {
            serde_json::json!({
                "number": number, "title": format!("Issue {number}"), "state": "open",
                "html_url": format!("http://{host}/team/repo/issues/{number}"), "labels": [],
                "repository": {"full_name": "team/repo"}, "assignees": [],
            })
        };
        let body = match (method, path.strip_prefix("/api/v1/repos/team/repo/")) {
            ("GET", Some("issues/42/dependencies")) => {
                let numbers = recorded.lock().unwrap().clone();
                serde_json::json!(numbers.into_iter().map(issue).collect::<Vec<_>>())
            }
            ("POST" | "DELETE", Some("issues/42/dependencies")) => {
                let body: serde_json::Value = serde_json::from_str(&request.body).unwrap();
                let number = body["index"].as_u64().unwrap();
                let mut recorded = recorded.lock().unwrap();
                match method {
                    "POST" => recorded.insert(number),
                    _ => recorded.remove(&number),
                };
                if method == "POST" && answers_lost.load(Ordering::SeqCst) {
                    return (409, Vec::new(), Vec::new());
                }
                issue(42)
            }
            ("GET", Some(item)) => match item.strip_prefix("issues/") {
                Some(number) => issue(number.parse().unwrap_or(1)),
                None => return (404, Vec::new(), Vec::new()),
            },
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    })
}

fn dependency(forge: &Forge, state: DependencyState) -> Option<Recording> {
    Some(Recording::Dependency {
        issue: forge.issue(42).parse().unwrap(),
        state,
    })
}

#[tokio::test]
async fn an_issue_blocker_becomes_a_dependency_of_the_assigned_issue() {
    let forge = Forge::new(&[42]).await;
    let recorded = forge.block(12, None).await.unwrap();
    assert_eq!(recorded, dependency(&forge, DependencyState::Written));
    assert_eq!(forge.recorded(), BTreeSet::from([12]));
    forge.unblock(12).await;
    assert!(forge.recorded().is_empty(), "{:?}", forge.recorded());
}

#[tokio::test]
async fn shoal_leaves_a_dependency_it_did_not_write() {
    let forge = Forge::new(&[42]).await;
    forge.recorded.lock().unwrap().insert(12);
    let recorded = forge.block(12, None).await.unwrap();
    assert_eq!(recorded, dependency(&forge, DependencyState::Existing));
    (forge.manager.spaces)
        .mark_space_done(
            &*forge.manager,
            &forge.selector(),
            Done::default(),
            &Attacher::User,
        )
        .await
        .unwrap();
    assert!(forge.blockers().await.is_empty());
    assert_eq!(forge.recorded(), BTreeSet::from([12]));
}

#[tokio::test]
async fn done_removes_the_dependency_shoal_wrote() {
    let forge = Forge::new(&[42]).await;
    forge.block(12, None).await.unwrap();
    (forge.manager.spaces)
        .mark_space_done(
            &*forge.manager,
            &forge.selector(),
            Done::default(),
            &Attacher::User,
        )
        .await
        .unwrap();
    assert!(forge.recorded().is_empty(), "{:?}", forge.recorded());
}

#[tokio::test]
async fn removing_the_dependency_on_the_forge_lifts_the_blocker() {
    let forge = Forge::new(&[42]).await;
    forge.block(12, None).await.unwrap();
    forge.block(13, None).await.unwrap();
    forge.recorded.lock().unwrap().remove(&12);
    let open = |number| ((BlockerKind::Issue, forge.issue(number)), Lookup::Open);
    let lookups: Lookups = [open(12), open(13)].into_iter().collect();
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
    assert!(how[0].1.contains("on the forge"), "{}", how[0].1);
    assert_eq!(forge.blockers().await, [forge.issue(13)]);
}

#[tokio::test]
async fn a_space_with_several_assigned_issues_names_the_one_a_blocker_holds_back() {
    let forge = Forge::new(&[42, 43]).await;
    let refused = forge.block(12, None).await.unwrap_err();
    assert!(format!("{refused:#}").contains("--issue"), "{refused:#}");
    let recorded = forge.block(12, Some(42)).await.unwrap();
    assert_eq!(recorded, dependency(&forge, DependencyState::Written));
}

#[tokio::test]
async fn a_dependency_stays_while_another_space_blocks_on_it() {
    let forge = Forge::new(&[42]).await;
    let sibling = forge.sibling().await;
    forge.block(12, None).await.unwrap();
    let shared = forge.block_in(&sibling, 12, None).await.unwrap();
    assert_eq!(shared, dependency(&forge, DependencyState::Existing));
    forge.unblock(12).await;
    assert_eq!(forge.recorded(), BTreeSet::from([12]));
    forge.unblock_in(&sibling, 12).await;
    assert!(forge.recorded().is_empty(), "{:?}", forge.recorded());
}

#[tokio::test]
async fn a_dependency_the_forge_took_before_its_answer_was_lost_stays_shoals() {
    let forge = Forge::new(&[42]).await;
    forge.answers_lost.store(true, Ordering::SeqCst);
    let recorded = forge.block(12, None).await.unwrap();
    assert_eq!(recorded, dependency(&forge, DependencyState::Writing));
    forge.answers_lost.store(false, Ordering::SeqCst);
    forge
        .manager
        .spaces
        .sync_dependencies(&*forge.manager)
        .await
        .unwrap();
    forge.unblock(12).await;
    assert!(forge.recorded().is_empty(), "{:?}", forge.recorded());
}

#[tokio::test]
async fn a_blocker_that_clears_takes_the_dependency_shoal_wrote_with_it() {
    let forge = Forge::new(&[42]).await;
    forge.block(12, None).await.unwrap();
    let closed = (
        (BlockerKind::Issue, forge.issue(12)),
        Lookup::Cleared("closed".into()),
    );
    let lookups: Lookups = [closed].into_iter().collect();
    (forge.manager.spaces)
        .clear_progress_blockers(&*forge.manager, &lookups)
        .await
        .unwrap();
    assert!(forge.blockers().await.is_empty());
    assert!(forge.recorded().is_empty(), "{:?}", forge.recorded());
}

#[tokio::test]
async fn a_write_whose_blocker_went_before_its_answer_is_removed() {
    let forge = Forge::new(&[42]).await;
    forge.answers_lost.store(true, Ordering::SeqCst);
    forge.block(12, None).await.unwrap();
    forge.answers_lost.store(false, Ordering::SeqCst);
    forge.unblock(12).await;
    assert!(forge.recorded().is_empty(), "{:?}", forge.recorded());
}

#[tokio::test]
async fn removing_the_space_removes_the_dependency_shoal_wrote() {
    let forge = Forge::new(&[42]).await;
    forge.block(12, None).await.unwrap();
    (forge.manager.spaces)
        .remove_selected(
            &*forge.manager,
            &forge.selector(),
            crate::removal::UnsavedWork::default(),
            crate::removal::InspectionPolicy::IncludeDirectoryProcesses,
        )
        .await
        .unwrap();
    assert!(forge.recorded().is_empty(), "{:?}", forge.recorded());
}
