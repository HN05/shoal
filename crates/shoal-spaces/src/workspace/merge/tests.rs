use crate::model::{MergeOptions, MergedBranch, Workspace};
use crate::scope::Caller;
use crate::stand_in;
use shoal_core::test_support::{commit, git, install_test_script, repository};
use shoal_ids::repository_ids::RepositoryId;
use std::{fs, path::PathBuf};

struct Fixture {
    repo: PathBuf,
    manager: stand_in::Fixture,
    repo_id: RepositoryId,
}

impl Fixture {
    async fn new() -> Self {
        let manager = stand_in::Fixture::new().await;
        let repo = repository(manager.root.path(), "repo with ' quotes & $literal");
        let repo_id = manager
            .register_repository(repo.to_str().unwrap().into(), None, None)
            .await
            .unwrap()
            .id;
        Self {
            repo,
            manager,
            repo_id,
        }
    }

    async fn add(&self, name: &str) -> Workspace {
        let created = self
            .manager
            .create_workspace(&self.repo_id, name.into(), None, None, None);
        created.await.unwrap()
    }

    /// A bare `origin` of the checkout, which tracks its default branch,
    /// with a clone that pushed a commit to it, which this returns.
    fn remote(&self) -> PathBuf {
        let root = self.manager.root.path();
        let branch = git(&self.repo, &["branch", "--show-current"]);
        let branch = branch.trim_end_matches('\n');
        let origin = root.join("origin.git");
        let (repo, origin) = (self.repo.to_str().unwrap(), origin.to_str().unwrap());
        git(&self.repo, &["clone", "--bare", repo, origin]);
        git(&self.repo, &["remote", "add", "origin", origin]);
        git(&self.repo, &["fetch", "origin"]);
        let upstream = format!("--set-upstream-to=origin/{branch}");
        git(&self.repo, &["branch", &upstream, branch]);
        let author = root.join("author");
        git(&self.repo, &["clone", origin, author.to_str().unwrap()]);
        fs::write(author.join("upstream"), "remote\n").unwrap();
        commit(&author, "upstream");
        git(&author, &["push", "origin", branch]);
        author
    }

    async fn merge(&self, name: &str) -> anyhow::Result<MergedBranch> {
        self.merge_and_push(name, false).await
    }

    /// Merge the workspace `name` as the user, which with `push` pushes
    /// the default branch afterwards, as the merge's push step does.
    async fn merge_and_push(&self, name: &str, push: bool) -> anyhow::Result<MergedBranch> {
        let selector = self.manager.named(name).await;
        let _guard = self.manager.gates.lock_git(&self.repo_id).await;
        let options = MergeOptions {
            push: Some(push),
            ..MergeOptions::default()
        };
        let plan = (self.manager.spaces)
            .prepare_merge(&*self.manager, &selector, &options, Caller::root())
            .await?;
        let push = plan.push.clone();
        let mut merged = crate::git::merge::finish_merge(plan).await?;
        if let Some(push) = push {
            crate::git::merge::push_merge(&self.repo, &push, &merged.commit).await?;
            merged.pushed_to = Some(push.remote);
        }
        Ok(merged)
    }
}

#[tokio::test]
async fn merge_refuses_dirty_checkouts_and_other_branches() {
    let f = Fixture::new().await;
    let workspace = f.add("worker").await;
    f.add("caller").await;
    fs::write(workspace.path.join("feature"), "work\n").unwrap();
    commit(&workspace.path, "feature");
    let main = git(&f.repo, &["rev-parse", "main"]);
    fs::write(f.repo.join("scratch"), "").unwrap();
    f.merge("worker").await.unwrap_err();
    fs::remove_file(f.repo.join("scratch")).unwrap();
    fs::write(workspace.path.join("scratch"), "").unwrap();
    f.merge("worker").await.unwrap_err();
    fs::remove_file(workspace.path.join("scratch")).unwrap();
    git(&workspace.path, &["switch", "--detach"]);
    f.merge("worker").await.unwrap_err();
    git(&workspace.path, &["switch", "worker"]);
    assert_eq!(git(&f.repo, &["rev-parse", "main"]), main);
}

#[tokio::test]
async fn merge_refreshes_the_default_branch_and_needs_it_outside_workspaces() {
    let f = Fixture::new().await;
    let workspace = f.add("worker").await;
    let author = f.remote();
    let upstream = git(&author, &["rev-parse", "HEAD"]);
    fs::write(workspace.path.join("feature"), "work\n").unwrap();
    commit(&workspace.path, "feature");
    let merged = f.merge("worker").await.unwrap();
    assert!(merged.default_refresh.updated);
    assert_eq!(merged.default_refresh.commit, upstream.trim());
    assert!(merged.updated && !merged.fast_forward);
    assert_eq!(
        git(&f.repo, &["rev-parse", "main^1"]).trim(),
        upstream.trim()
    );
    assert_eq!(
        fs::read_to_string(f.repo.join("feature")).unwrap(),
        "work\n"
    );
    assert_eq!(
        fs::read_to_string(f.repo.join("upstream")).unwrap(),
        "remote\n"
    );
    assert_eq!(git(&f.repo, &["for-each-ref", "refs/shoal/"]), "");
    // Without a checkout of the default branch the merge commit is made
    // aside and the default branch moves to it.
    git(&f.repo, &["switch", "-c", "side"]);
    let main = git(&f.repo, &["rev-parse", "main"]);
    fs::write(workspace.path.join("feature"), "diverged\n").unwrap();
    commit(&workspace.path, "feature");
    let merged = f.merge("worker").await.unwrap();
    assert!(merged.updated && !merged.fast_forward);
    assert_eq!(
        git(&f.repo, &["rev-parse", "main"]).trim(),
        merged.commit.as_str()
    );
    assert_eq!(git(&f.repo, &["rev-parse", "main^1"]), main);
    // A branch that has the default branch fast-forwards it.
    git(&workspace.path, &["merge", "--no-edit", "main"]);
    fs::write(workspace.path.join("feature"), "ahead\n").unwrap();
    commit(&workspace.path, "feature");
    let expected = git(&workspace.path, &["rev-parse", "HEAD"]);
    let merged = f.merge("worker").await.unwrap();
    assert!(merged.updated && merged.fast_forward);
    assert_eq!(git(&f.repo, &["rev-parse", "main"]), expected);
    // A managed workspace holding the default branch blocks merging.
    let holder = f.add("holder").await;
    git(&holder.path, &["switch", "main"]);
    fs::write(workspace.path.join("feature"), "held\n").unwrap();
    commit(&workspace.path, "feature");
    f.merge("worker").await.unwrap_err();
    assert!(f.merge("holder").await.is_err());
    assert_eq!(git(&f.repo, &["rev-parse", "main"]), expected);
}

#[tokio::test]
async fn merge_pushes_the_default_branch_to_its_upstream() {
    let f = Fixture::new().await;
    let workspace = f.add("worker").await;
    fs::write(workspace.path.join("feature"), "work\n").unwrap();
    commit(&workspace.path, "feature");
    let main = git(&f.repo, &["rev-parse", "main"]);
    f.merge_and_push("worker", true).await.unwrap_err();
    assert_eq!(git(&f.repo, &["rev-parse", "main"]), main);
    f.remote();
    let origin = f.manager.root.path().join("origin.git");
    let merged = f.merge_and_push("worker", true).await.unwrap();
    assert_eq!(merged.pushed_to.as_deref(), Some("origin"));
    assert_eq!(git(&origin, &["rev-parse", "main"]).trim(), merged.commit);
    assert_eq!(
        git(&f.repo, &["rev-parse", "origin/main"]).trim(),
        merged.commit
    );
    // A rejected push keeps the merge and says so.
    let hook = origin.join("hooks/pre-receive");
    install_test_script(&hook, "#!/bin/sh\nexit 1\n");
    fs::write(workspace.path.join("feature"), "more\n").unwrap();
    commit(&workspace.path, "feature");
    let expected = git(&workspace.path, &["rev-parse", "HEAD"]);
    f.merge_and_push("worker", true).await.unwrap_err();
    assert_eq!(git(&f.repo, &["rev-parse", "main^2"]), expected);
    assert_eq!(git(&origin, &["rev-parse", "main"]).trim(), merged.commit);
}
