use crate::daemon::scope::Caller;
use crate::daemon::workspace::merge::pushed::*;
use crate::model::{MergePlan, MergedBranch};
use std::{fs, path::PathBuf, sync::Arc};

use crate::{
    daemon::{
        Manager,
        test_support::{commit, configure, git, manager, repository},
    },
    forge::items::action::MergeMethod,
    model::{MergeOptions, Workspace},
};
use shoal_protocol::space_names::SpaceSelector;

/// A workspace of a repository whose `main` tracks `origin`'s, a local
/// repository.
struct Fixture {
    root: tempfile::TempDir,
    repo: PathBuf,
    manager: Arc<Manager>,
    workspace: Workspace,
}

impl Fixture {
    async fn new() -> Self {
        let (root, manager) = manager().await;
        let repo = repository(root.path(), "repo");
        let origin = root.path().join("origin.git");
        let origin = origin.to_str().unwrap();
        git(&repo, &["clone", "--bare", repo.to_str().unwrap(), origin]);
        git(&repo, &["remote", "add", "origin", origin]);
        git(&repo, &["fetch", "origin"]);
        git(&repo, &["branch", "--set-upstream-to=origin/main", "main"]);
        let id = manager
            .repositories
            .register(repo.to_str().unwrap().into(), None, None)
            .await
            .unwrap()
            .id;
        let workspace = manager
            .create_workspace(&id, "worker".into(), None, None, None)
            .await
            .unwrap();
        Self {
            root,
            repo,
            manager,
            workspace,
        }
    }

    /// Merge the workspace's branch into `main` as a merge execution does,
    /// then push it as the merge's push step does.
    async fn merge_and_push(&self) -> (MergePlan, MergedBranch) {
        let selector = SpaceSelector::id(&self.workspace.id);
        let options = MergeOptions {
            push: Some(true),
            method: Some(MergeMethod::Merge),
            ..MergeOptions::default()
        };
        let plan = self
            .manager
            .spaces
            .prepare_merge(&*self.manager, &selector, &options, Caller::root())
            .await;
        let plan = plan.unwrap();
        let merged = crate::git::merge::finish_merge(plan.clone()).await.unwrap();
        let push = plan.push.as_ref().unwrap();
        crate::git::merge::push_merge(&self.repo, push, &merged.commit)
            .await
            .unwrap();
        (plan, merged)
    }

    /// Commit to the workspace's branch.
    fn work(&self) {
        fs::write(self.workspace.path.join("feature"), "work\n").unwrap();
        commit(&self.workspace.path, "feature");
    }

    fn main(&self) -> String {
        git(&self.repo, &["rev-parse", "main"]).trim().to_owned()
    }

    /// Push `origin` to the repository `name`, a copy of `origin`'s, and
    /// return its path.
    fn push_to(&self, name: &str) -> String {
        let pushed = self.root.path().join(name);
        let pushed = pushed.to_str().unwrap().to_owned();
        let origin = self.root.path().join("origin.git");
        git(
            &self.repo,
            &["clone", "--bare", origin.to_str().unwrap(), &pushed],
        );
        git(&self.repo, &["config", "remote.origin.pushurl", &pushed]);
        pushed
    }
}

#[tokio::test]
async fn a_push_names_the_tip_it_published_and_the_url_it_pushed_to() {
    let f = Fixture::new().await;
    let pushed_to = f.push_to("push.git");
    f.work();
    let (plan, merged) = f.merge_and_push().await;
    let workspace = (&f.workspace.id, f.repo.as_path());
    let pushed = pushed_merge(workspace, plan.push.as_ref().unwrap(), &merged);
    let pushed = pushed.await.unwrap();
    assert_eq!(
        (
            pushed.remotes,
            pushed.branch.as_str(),
            pushed.commit.as_str()
        ),
        (vec![pushed_to], "main", f.main().as_str())
    );
}

#[tokio::test]
async fn a_push_to_a_repository_on_no_forge_follows_no_runs() {
    let f = Fixture::new().await;
    configure(&f.manager, "[pr]\nwatch_merge_runs = true\n").await;
    f.work();
    let (plan, merged) = f.merge_and_push().await;
    let workspace = (&f.workspace.id, f.repo.as_path());
    f.manager
        .spaces
        .follow_pushed_merge_runs(&*f.manager, workspace, plan.push.as_ref().unwrap(), &merged)
        .await;
    assert!(!f.manager.links.awaits_merge_runs(&f.workspace.id));
}
