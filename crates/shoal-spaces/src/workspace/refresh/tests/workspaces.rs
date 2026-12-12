use crate::model::{Refreshed, Repository, Workspace};
use crate::scope::{Access, Caller, ScopedExecution};
use crate::stand_in;
use crate::state::WorkspaceState;
use anyhow::Result;
use shoal_core::test_support::{commit, git, repository};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{protocol::CommitStart, space_names::SpaceSelector};
use std::{fs, path::Path, sync::Arc};

struct Fixture {
    manager: stand_in::Fixture,
    repo: Repository,
}

impl Fixture {
    async fn new() -> Self {
        let manager = stand_in::Fixture::new().await;
        let checkout = repository(manager.root.path(), "repo");
        Self::registered(manager, &checkout).await
    }

    /// A fixture whose registered checkout is a clone of `origin`.
    async fn cloned() -> (Self, std::path::PathBuf) {
        Self::cloned_over(stand_in::Fixture::new().await).await
    }

    /// [`Self::cloned`], whose forge reports the PR `reported` holds.
    async fn cloned_reporting(reported: Reported) -> (Self, std::path::PathBuf) {
        let manager = stand_in::Fixture::supplying(stand_in::CONFIG, move |daemon| {
            daemon.alone();
            let recorded = daemon.recorded.clone();
            daemon.items = Box::new(stand_in::items::OnePull(recorded, reported.clone()));
        });
        Self::cloned_over(manager.await).await
    }

    async fn cloned_over(manager: stand_in::Fixture) -> (Self, std::path::PathBuf) {
        let root = manager.root.path().to_path_buf();
        let origin = repository(&root, "origin");
        git(&root, &["clone", "-q", origin.to_str().unwrap(), "clone"]);
        (Self::registered(manager, &root.join("clone")).await, origin)
    }

    async fn registered(manager: stand_in::Fixture, checkout: &Path) -> Self {
        let repo = manager
            .register_repository(checkout.to_str().unwrap().into(), None, None)
            .await
            .unwrap();
        Self { manager, repo }
    }

    async fn workspace(&self, name: &str, base: Option<&str>) -> Workspace {
        (self.manager)
            .create_workspace(&self.repo.id, name.into(), base.map(Into::into), None, None)
            .await
            .unwrap()
    }

    async fn refresh(&self, workspace: &Workspace) -> Result<Refreshed> {
        self.refresh_as(workspace, Caller::root()).await
    }

    async fn refresh_as(&self, workspace: &Workspace, caller: &Caller) -> Result<Refreshed> {
        (self.manager)
            .spaces
            .refresh_workspace(&*self.manager, &SpaceSelector::id(&workspace.id), caller)
            .await
    }

    async fn state(&self, workspace: &Workspace) -> WorkspaceState {
        (self.manager.spaces.workspace_by_id(&workspace.id).await)
            .unwrap()
            .state
    }
}

fn head(path: &Path) -> String {
    git(path, &["rev-parse", "HEAD"]).trim().to_owned()
}

/// Commit a new file `name` at `path`, returning the commit.
fn add_commit(path: &Path, name: &str) -> String {
    fs::write(path.join(name), format!("{name}\n")).unwrap();
    commit(path, name);
    head(path)
}

#[tokio::test]
async fn a_branch_workspace_fast_forwards_to_the_default_branch_once() {
    let f = Fixture::new().await;
    let workspace = f.workspace("topic", None).await;
    let start = head(&workspace.path);
    let main = add_commit(&f.repo.path, "later");

    let refreshed = f.refresh(&workspace).await.unwrap();
    assert_eq!(
        (
            refreshed.from.as_str(),
            refreshed.to.as_str(),
            refreshed.up_to_date
        ),
        (start.as_str(), main.as_str(), false)
    );
    assert_eq!(refreshed.target, "main");
    assert_eq!(head(&workspace.path), main);
    assert_eq!(f.state(&workspace).await, WorkspaceState::Ready);

    let again = f.refresh(&workspace).await.unwrap();
    assert!(again.up_to_date);
    assert_eq!(again.to, main);
}

#[tokio::test]
async fn a_failed_sync_refreshes_to_the_local_default_branch() {
    let f = Fixture::new().await;
    let workspace = f.workspace("topic", None).await;
    let missing = f.repo.path.with_file_name("missing");
    git(
        &f.repo.path,
        &["remote", "add", "origin", missing.to_str().unwrap()],
    );
    // What a clone of the now missing origin left.
    git(
        &f.repo.path,
        &["update-ref", "refs/remotes/origin/main", "main"],
    );
    let head = [
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/main",
    ];
    git(&f.repo.path, &head);
    let main = add_commit(&f.repo.path, "later");

    let refreshed = f.refresh(&workspace).await.unwrap();
    assert_eq!(refreshed.to, main);
}

#[tokio::test]
async fn a_stacked_workspace_fast_forwards_to_its_base_workspaces_branch() {
    let f = Fixture::new().await;
    let base = f.workspace("base", None).await;
    let child = f.workspace("child", Some("base")).await;
    assert!(child.base_workspace.is_some());
    let tip = add_commit(&base.path, "base-work");
    add_commit(&f.repo.path, "main-work");

    let refreshed = f.refresh(&child).await.unwrap();
    assert_eq!(refreshed.target, "base");
    assert_eq!(head(&child.path), tip);
}

#[tokio::test]
async fn a_branch_with_an_upstream_fast_forwards_to_it() {
    let (f, origin) = Fixture::cloned().await;
    let workspace = f.workspace("topic", None).await;
    git(&workspace.path, &["push", "-q", "-u", "origin", "topic"]);
    git(&origin, &["switch", "-q", "topic"]);
    let pushed = add_commit(&origin, "pushed");
    git(&origin, &["switch", "-q", "main"]);
    add_commit(&origin, "main-work");

    let refreshed = f.refresh(&workspace).await.unwrap();
    assert_eq!(refreshed.target, "origin/topic");
    assert_eq!(head(&workspace.path), pushed);
}

#[tokio::test]
async fn commits_and_changes_of_its_own_are_refused_without_moving_it() {
    let f = Fixture::new().await;
    let workspace = f.workspace("topic", None).await;
    let own = add_commit(&workspace.path, "own");
    add_commit(&f.repo.path, "later");

    let refused = f.refresh(&workspace).await.unwrap_err().to_string();
    assert!(refused.contains("1 commit(s)"), "{refused}");
    assert!(refused.contains("git rebase main"), "{refused}");
    assert_eq!(head(&workspace.path), own);
    assert_eq!(f.state(&workspace).await, WorkspaceState::Ready);

    git(&workspace.path, &["reset", "-q", "--hard", "HEAD~1"]);
    fs::write(workspace.path.join("unsaved"), "unsaved\n").unwrap();
    let refused = f.refresh(&workspace).await.unwrap_err().to_string();
    assert!(
        refused.contains("uncommitted changes to unsaved"),
        "{refused}"
    );
    assert!(!refused.contains("commit(s)"), "{refused}");
}

#[tokio::test]
async fn an_unchanged_base_leaves_a_workspace_with_its_own_work_up_to_date() {
    let f = Fixture::new().await;
    let workspace = f.workspace("topic", None).await;
    let own = add_commit(&workspace.path, "own");
    fs::write(workspace.path.join("unsaved"), "unsaved\n").unwrap();

    let refreshed = f.refresh(&workspace).await.unwrap();
    assert!(refreshed.up_to_date);
    assert_eq!(head(&workspace.path), own);
}

#[tokio::test]
async fn another_execution_refuses_a_refresh_and_the_callers_own_does_not() {
    let f = Fixture::new().await;
    let workspace = f.workspace("topic", None).await;
    let main = add_commit(&f.repo.path, "later");
    let agent = f.manager.run_agent(&workspace.id).await;
    let refused = f.refresh(&workspace).await.unwrap_err().to_string();
    assert!(refused.contains("shoal stop"), "{refused}");
    assert_eq!(f.state(&workspace).await, WorkspaceState::Ready);

    let own = caller(&workspace.id, agent.as_str());
    f.refresh_as(&workspace, &own).await.unwrap();
    assert_eq!(head(&workspace.path), main);
}

#[tokio::test]
async fn a_chat_has_nothing_to_refresh() {
    let f = Fixture::new().await;
    let chat = f.manager.chat("talk", "chat", Some(&f.repo), None).await;
    let refused = (f.manager)
        .spaces
        .refresh_workspace(&*f.manager, &SpaceSelector::id(&chat.id), Caller::root())
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("has no worktree"), "{refused}");
}

#[tokio::test]
async fn a_workspace_made_for_a_branch_moves_to_its_tip_and_one_at_a_tag_stays() {
    let f = Fixture::new().await;
    git(&f.repo.path, &["tag", "v1"]);
    git(&f.repo.path, &["branch", "topic"]);
    let at = async |revision: &str| {
        let start = CommitStart::Revision(Some(revision.into()));
        (f.manager)
            .spaces
            .create_commit_workspace(
                &*f.manager,
                (&f.repo.id).into(),
                (SpaceId::root(), Caller::root()),
                start,
                Default::default(),
            )
            .await
            .unwrap()
    };
    let tagged = at("v1").await;
    let topic = at("topic").await;
    let advance_topic = |name: &str| {
        git(&f.repo.path, &["switch", "-q", "topic"]);
        let tip = add_commit(&f.repo.path, name);
        git(&f.repo.path, &["switch", "-q", "main"]);
        tip
    };
    let tip = advance_topic("tip");

    let refreshed = f.refresh(&topic).await.unwrap();
    assert_eq!(
        (refreshed.target.as_str(), refreshed.to.as_str()),
        ("topic", tip.as_str())
    );
    assert_eq!(refreshed.workspace.at().unwrap().commit, tip);
    assert_eq!(head(&topic.path), tip);
    let tag = f.refresh(&tagged).await.unwrap();
    assert_eq!((tag.target.as_str(), tag.up_to_date), ("tag v1", true));

    let own = add_commit(&topic.path, "own");
    advance_topic("later");
    let refused = f.refresh(&topic).await.unwrap_err().to_string();
    assert!(refused.contains("after its starting commit"), "{refused}");
    assert_eq!(head(&topic.path), own);
}

#[tokio::test]
async fn a_prs_workspace_at_a_commit_moves_to_the_head_its_forge_reports() {
    let reported = Reported::new(std::sync::Mutex::new(pull_nine(None)));
    let (f, origin) = Fixture::cloned_reporting(reported.clone()).await;
    let push_head = |name: &str| {
        let head = add_commit(&origin, name);
        git(&origin, &["update-ref", "refs/pull/9/head", &head]);
        *reported.lock().unwrap() = pull_nine(Some(&head));
        head
    };
    let first = push_head("first");
    let url = "https://forge.example/team/repo/pulls/9";
    let opened = (f.manager)
        .spaces
        .open_pull_head(
            &*f.manager,
            (&f.repo.id).into(),
            url.parse().unwrap(),
            crate::protocol::PullHead {
                number: crate::forge::numbers::PullNumber::new(9),
                reference: "refs/pull/9/head".into(),
                commit: first.into(),
                base: None,
            },
            Default::default(),
            Caller::root(),
        )
        .await
        .unwrap();
    let second = push_head("second");

    let refreshed = f.refresh(&opened.workspace).await.unwrap();
    assert_eq!(
        (refreshed.target.as_str(), refreshed.to.as_str()),
        ("pr9's head", second.as_str())
    );
    assert_eq!(refreshed.workspace.at().unwrap().commit, second);
    assert_eq!(head(&opened.workspace.path), second);
}

/// A PR the forge reports, which its test may change.
type Reported = Arc<std::sync::Mutex<crate::forge::PullRequest>>;

/// PR 9 from the branch `topic`, whose head the forge serves as
/// `refs/pull/9/head` and reports at `head`.
fn pull_nine(head: Option<&str>) -> crate::forge::PullRequest {
    crate::forge::PullRequest {
        number: crate::forge::numbers::PullNumber::new(9),
        title: "Fix".into(),
        url: "https://forge.example/team/repo/pulls/9".parse().unwrap(),
        labels: Vec::new(),
        head: "topic".into(),
        base: "main".into(),
        head_commit: head.map(Into::into),
        fork: false,
        head_ref: Some("refs/pull/9/head".into()),
        head_repository: Some("team/repo".into()),
        maintainer_edits: None,
    }
}

/// The scoped execution `execution` of the space `space`.
fn caller(space: &SpaceId, execution: &str) -> Caller {
    Caller {
        space_id: space.clone(),
        execution: Some(ScopedExecution {
            id: execution.into(),
            kind: shoal_protocol::executions::ExecutionKind::Command,
            agent_execution: None,
        }),
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    }
}
