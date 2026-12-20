use crate::merges::record::MergeState;
use crate::scope::Caller;
use crate::stand_in;
use crate::{
    forge::items::action::MergeMethod,
    model::{MergeOptions, UnmergePlan, Unmerged, Workspace},
};
use shoal_core::test_support::{commit, git, repository};
use shoal_daemon_base::merges::RecordChange;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::protocol::operations::OperationSpec;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;
use std::{fs, path::PathBuf};

/// A registered repository whose workspaces merge into `main`.
pub(crate) struct Fixture {
    pub(crate) repo: PathBuf,
    pub(crate) manager: stand_in::Fixture,
    repo_id: RepositoryId,
}

impl Fixture {
    pub(crate) async fn new() -> Self {
        let manager = stand_in::Fixture::new().await;
        let repo = repository(manager.root.path(), "repo");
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

    /// A workspace whose branch has one commit writing `file`.
    pub(crate) async fn add(&self, name: &str, file: &str) -> Workspace {
        let workspace = self
            .manager
            .create_workspace(&self.repo_id, name.into(), None, None, None)
            .await
            .unwrap();
        write_commit(&workspace.path, file, name);
        workspace
    }

    /// Merge the workspace `name` and update the records, as a merge
    /// execution does.
    pub(crate) async fn merge(&self, name: &str) {
        self.merge_by(name, MergeMethod::Merge).await.unwrap();
    }

    /// Merge the workspace `name` by `method` and update the records, as a
    /// merge execution does, whether or not the worker succeeds.
    async fn merge_by(&self, name: &str, method: MergeMethod) -> anyhow::Result<()> {
        let _guard = self.manager.gates.lock_git(&self.repo_id).await;
        let options = MergeOptions {
            method: Some(method),
            ..MergeOptions::default()
        };
        let selector = self.manager.named(name).await;
        let plan = (self.manager.spaces)
            .prepare_merge(&*self.manager, &selector, &options, Caller::root())
            .await?;
        let merged = crate::git::merge::finish_merge(plan.clone()).await;
        let change = RecordChange::Merge(Box::new(plan));
        self.manager.spaces.update_merge_records(&change).await;
        merged.map(drop)
    }

    /// The method and result of each recorded merge, oldest first.
    async fn recorded(&self) -> Vec<(String, String)> {
        let merges = self.manager.spaces.recorded_local_merges().await.unwrap();
        (merges.into_iter())
            .map(|recorded| {
                let merge = recorded.merge;
                (merge.method.to_string(), merge.result.to_string())
            })
            .collect()
    }

    /// Undo the workspace `name`'s latest merge as a recorded unmerge whose
    /// worker takes each step.
    async fn unmerge(&self, name: &str) -> anyhow::Result<Unmerged> {
        let workspace = self.manager.named(name).await;
        let spec = OperationSpec::Unmerge { workspace };
        let daemon = self.manager.daemon();
        let starting = (self.manager.spaces).start_operation(&daemon, spec, None, Caller::root());
        crate::unmerges::tests::run(&self.manager, &starting.await?).await
    }

    pub(crate) fn main(&self) -> String {
        rev(&self.repo, "main")
    }

    /// Whether `main` holds `commit`.
    fn holds(&self, commit: &str) -> bool {
        let branches = ["branch", "--contains", commit, "--list", "main"];
        git(&self.repo, &branches).contains("main")
    }
}

/// Take the Git steps of an unmerge of `plan` as the daemon takes them.
async fn finish(plan: &UnmergePlan) -> anyhow::Result<()> {
    let target = match plan.tip == plan.result {
        true => plan.previous.clone(),
        false => crate::git::unmerge::replay_unmerge(plan).await?.0,
    };
    crate::git::unmerge::undo_merge(plan, &target).await?;
    crate::git::unmerge::recreate_branch(plan).await.map(drop)
}

fn rev(repo: &std::path::Path, revision: &str) -> String {
    git(repo, &["rev-parse", revision]).trim().to_owned()
}

fn write_commit(path: &std::path::Path, file: &str, text: &str) {
    fs::write(path.join(file), format!("{text}\n")).unwrap();
    commit(path, file);
}

#[tokio::test]
async fn a_removed_workspace_is_restored_before_its_merge_is_undone() {
    let f = Fixture::new().await;
    let worker = f.add("worker", "feature").await;
    let (before, head) = (f.main(), rev(&worker.path, "HEAD"));
    f.merge("worker").await;
    f.manager
        .spaces
        .remove_selected(
            &*f.manager,
            &SpaceSelector::id(&worker.id),
            crate::removal::UnsavedWork::All,
            crate::removal::InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let error = f
        .manager
        .spaces
        .unmerge_workspace(&SpaceSelector::id(&worker.id))
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains(&format!("restore it with shoal restore {}", worker.id)),
        "{error:#}"
    );
    assert_ne!(f.main(), before);

    f.manager
        .restore_workspace(&f.manager.named("worker").await)
        .await
        .unwrap();
    f.unmerge("worker").await.unwrap();
    assert_eq!(f.main(), before);
    assert_eq!(rev(&f.repo, "worker"), head);
}

#[tokio::test]
async fn a_commit_made_after_the_unmerge_was_planned_is_kept() {
    let f = Fixture::new().await;
    f.add("worker", "feature").await;
    f.merge("worker").await;
    let _guard = f.manager.gates.lock_git(&f.repo_id).await;
    let plan = f
        .manager
        .spaces
        .prepare_unmerge(&*f.manager, &f.manager.named("worker").await)
        .await
        .unwrap();
    write_commit(&f.repo, "later", "made meanwhile");
    let main = f.main();
    let error = finish(&plan).await.unwrap_err();
    assert!(
        error.to_string().contains("changed during the unmerge"),
        "{error:#}"
    );
    assert_eq!(f.main(), main);
}

#[tokio::test]
async fn a_merge_pushed_after_the_unmerge_was_planned_is_kept() {
    let f = Fixture::new().await;
    let origin = f.manager.root.path().join("origin.git");
    let origin = origin.to_str().unwrap();
    git(&f.repo, &["init", "-q", "--bare", "-b", "main", origin]);
    git(&f.repo, &["remote", "add", "origin", origin]);
    git(&f.repo, &["push", "-q", "-u", "origin", "main"]);
    f.add("worker", "feature").await;
    f.merge("worker").await;
    let _guard = f.manager.gates.lock_git(&f.repo_id).await;
    let plan = f
        .manager
        .spaces
        .prepare_unmerge(&*f.manager, &f.manager.named("worker").await)
        .await
        .unwrap();
    git(&f.repo, &["push", "-q", "origin", "main"]);
    let main = f.main();
    let error = finish(&plan).await.unwrap_err();
    assert!(
        error.to_string().contains("upstream got the merge"),
        "{error:#}"
    );
    assert_eq!(f.main(), main);
}

#[tokio::test]
async fn a_default_branch_checked_out_during_the_unmerge_is_left_as_it_is() {
    let f = Fixture::new().await;
    // The remote names main the default branch while it is not checked out.
    let origin = f.manager.root.path().join("origin.git");
    let origin = origin.to_str().unwrap();
    git(&f.repo, &["init", "-q", "--bare", "-b", "main", origin]);
    git(&f.repo, &["remote", "add", "origin", origin]);
    git(&f.repo, &["push", "-q", "-u", "origin", "main"]);
    git(&f.repo, &["remote", "set-head", "origin", "main"]);
    f.add("worker", "feature").await;
    f.merge("worker").await;
    git(&f.repo, &["switch", "-q", "-c", "elsewhere"]);
    let _guard = f.manager.gates.lock_git(&f.repo_id).await;
    let plan = f
        .manager
        .spaces
        .prepare_unmerge(&*f.manager, &f.manager.named("worker").await)
        .await
        .unwrap();
    assert!(plan.checkout.is_none());
    git(&f.repo, &["switch", "-q", "main"]);
    let main = f.main();
    let error = finish(&plan).await.unwrap_err();
    assert!(
        error.to_string().contains("checked out during the unmerge"),
        "{error:#}"
    );
    assert_eq!(f.main(), main);
    assert_eq!(git(&f.repo, &["status", "--porcelain"]), "");
}

#[tokio::test]
async fn other_changes_to_main_after_a_refused_replay_rewrite_no_record() {
    let f = Fixture::new().await;
    f.add("first", "first").await;
    f.add("second", "second").await;
    let before = f.main();
    f.merge("first").await;
    f.merge("second").await;
    let plan = {
        let _guard = f.manager.gates.lock_git(&f.repo_id).await;
        f.manager
            .spaces
            .prepare_unmerge(&*f.manager, &f.manager.named("first").await)
            .await
            .unwrap()
    };
    // The worker refused; main then went back to before both merges and
    // gained one unrelated commit, as long as the history it replaced and
    // with the second merge's author, date and message.
    let second = f.main();
    git(&f.repo, &["reset", "-q", "--hard", &before]);
    fs::write(f.repo.join("unrelated"), "unrelated\n").unwrap();
    git(&f.repo, &["add", "unrelated"]);
    git(&f.repo, &["commit", "-q", "-C", &second]);
    let unrelated = f.main();
    let now = unrelated.as_str().into();
    f.manager.spaces.update_unmerged_records(&plan, &now).await;
    let error = f.unmerge("second").await.unwrap_err();
    assert!(
        error.to_string().contains("no local merge of second"),
        "{error:#}"
    );
    assert_eq!(f.main(), unrelated);
}

#[tokio::test]
async fn the_latest_merge_moves_main_back_whether_it_fast_forwarded_or_not() {
    let f = Fixture::new().await;
    let worker = f.add("worker", "feature").await;
    let before = f.main();
    f.merge("worker").await;
    assert_eq!(f.main(), rev(&worker.path, "HEAD"));
    let unmerged = f.unmerge("worker").await.unwrap();
    assert_eq!(
        (unmerged.commit.as_str(), unmerged.replayed),
        (before.as_str(), 0)
    );
    assert_eq!(f.main(), before);
    assert!(!f.repo.join("feature").exists());
    assert_eq!(git(&f.repo, &["status", "--porcelain"]), "");
    assert_eq!(rev(&f.repo, "worker"), rev(&worker.path, "HEAD"));
    assert!(!unmerged.branch_recreated);
    let error = f.unmerge("worker").await.unwrap_err();
    assert!(
        error.to_string().contains("no local merge of worker"),
        "{error:#}"
    );

    // Diverged histories merged with a merge commit.
    write_commit(&f.repo, "tracked", "main side");
    let before = f.main();
    f.merge("worker").await;
    assert_eq!(rev(&f.repo, "main^2"), rev(&worker.path, "HEAD"));
    f.unmerge("worker").await.unwrap();
    assert_eq!(f.main(), before);
    assert!(!f.repo.join("feature").exists());

    // A branch that merged main in fast-forwards main, whose commit before
    // the merge is then a second parent.
    git(&worker.path, &["merge", "-q", "--no-edit", "main"]);
    f.merge("worker").await;
    assert_eq!(f.main(), rev(&worker.path, "HEAD"));
    assert_eq!(rev(&f.repo, "main^2"), before);
    f.unmerge("worker").await.unwrap();
    assert_eq!(f.main(), before);
}

#[tokio::test]
async fn an_older_merge_is_taken_out_by_replaying_later_merges() {
    let f = Fixture::new().await;
    let first = f.add("first", "first").await;
    let second = f.add("second", "second").await;
    write_commit(&f.repo, "tracked", "main side");
    let before = f.main();
    f.merge("first").await;
    f.merge("second").await;
    let unmerged = f.unmerge("first").await.unwrap();
    assert_eq!(unmerged.replayed, 1);
    assert!(!f.holds(&rev(&first.path, "HEAD")));
    assert!(f.holds(&rev(&second.path, "HEAD")));
    assert_eq!(rev(&f.repo, "main^1"), before);
    assert_eq!(rev(&f.repo, "main^2"), rev(&second.path, "HEAD"));
    assert_eq!(git(&f.repo, &["status", "--porcelain"]), "");
    // The replayed merge's record follows its new commit, so it can be
    // undone in turn.
    f.unmerge("second").await.unwrap();
    assert_eq!(f.main(), before);
}

/// Merge a workspace of two commits by `method` after a commit of main's
/// own, and another after it with a merge commit, then undo the first,
/// replaying the second, and the second in turn.
async fn later_merges_replay_when_a_merge_by(method: MergeMethod) {
    let f = Fixture::new().await;
    let first = f.add("first", "first").await;
    write_commit(&first.path, "notes", "first's notes");
    let second = f.add("second", "second").await;
    write_commit(&f.repo, "tracked", "main side");
    let before = f.main();
    f.merge_by("first", method).await.unwrap();
    assert!(f.repo.join("first").exists() && f.repo.join("notes").exists());
    assert!(!f.holds(&rev(&first.path, "HEAD")));
    let copies = match method {
        MergeMethod::Squash => 1,
        _ => 2,
    };
    assert_eq!(rev(&f.repo, &format!("main~{copies}")), before);
    assert_eq!(f.recorded().await, [(method.to_string(), f.main())]);

    f.merge("second").await;
    let unmerged = f.unmerge("first").await.unwrap();
    assert_eq!(unmerged.replayed, 1);
    assert!(!f.repo.join("first").exists() && !f.repo.join("notes").exists());
    assert!(f.repo.join("second").exists());
    assert_eq!(rev(&f.repo, "main^1"), before);
    assert_eq!(rev(&f.repo, "main^2"), rev(&second.path, "HEAD"));
    assert_eq!(rev(&f.repo, "first"), rev(&first.path, "HEAD"));
    f.unmerge("second").await.unwrap();
    assert_eq!(f.main(), before);
    assert_eq!(git(&f.repo, &["status", "--porcelain"]), "");
}

#[tokio::test]
async fn a_squash_merge_is_undone_with_later_merges_replayed() {
    later_merges_replay_when_a_merge_by(MergeMethod::Squash).await;
}

#[tokio::test]
async fn a_rebase_merge_is_undone_with_later_merges_replayed() {
    later_merges_replay_when_a_merge_by(MergeMethod::Rebase).await;
}

#[tokio::test]
async fn a_squash_merge_moves_main_s_checkout_whatever_its_merge_options() {
    let f = Fixture::new().await;
    f.add("first", "first").await;
    write_commit(&f.repo, "tracked", "main side");
    git(&f.repo, &["config", "branch.main.mergeOptions", "--squash"]);
    let before = f.main();
    f.merge_by("first", MergeMethod::Squash).await.unwrap();
    assert_eq!(rev(&f.repo, "main~1"), before);
    assert_eq!(git(&f.repo, &["status", "--porcelain"]), "");
    assert_eq!(f.recorded().await, [("squash".to_owned(), f.main())]);
}

#[tokio::test]
async fn a_rebase_merge_onto_a_renamed_file_is_undone_whole() {
    let f = Fixture::new().await;
    let first = f.add("first", "first").await;
    write_commit(&first.path, "tracked", "first's edit");
    git(&f.repo, &["mv", "tracked", "moved"]);
    git(&f.repo, &["commit", "-q", "-m", "Move tracked"]);
    let before = f.main();
    f.merge_by("first", MergeMethod::Rebase).await.unwrap();
    assert_eq!(
        fs::read_to_string(f.repo.join("moved")).unwrap(),
        "first's edit\n"
    );
    assert_eq!(f.recorded().await, [("rebase".to_owned(), f.main())]);
    f.unmerge("first").await.unwrap();
    assert_eq!(f.main(), before);
    assert_eq!(
        fs::read_to_string(f.repo.join("moved")).unwrap(),
        "initial\n"
    );
}

/// Merge by `method` a workspace whose change conflicts with main's.
async fn a_conflicting_merge_by(method: MergeMethod) {
    let f = Fixture::new().await;
    f.add("first", "tracked").await;
    write_commit(&f.repo, "tracked", "main side");
    let main = f.main();
    let error = f.merge_by("first", method).await.unwrap_err();
    assert!(error.to_string().contains("nothing changed"), "{error:#}");
    assert_eq!(f.main(), main);
    assert_eq!(git(&f.repo, &["status", "--porcelain"]), "");
    assert!(f.recorded().await.is_empty());
}

#[tokio::test]
async fn a_conflicting_squash_merge_leaves_main_as_it_was() {
    a_conflicting_merge_by(MergeMethod::Squash).await;
}

#[tokio::test]
async fn a_conflicting_rebase_merge_leaves_main_as_it_was() {
    a_conflicting_merge_by(MergeMethod::Rebase).await;
}

/// The refusal to unmerge a merge by `method` once main went to its
/// upstream, with main's commit before the merge and after it.
async fn pushed_refusal(method: MergeMethod) -> (String, String, String) {
    let f = Fixture::new().await;
    let first = f.add("first", "first").await;
    write_commit(&first.path, "notes", "first's notes");
    write_commit(&f.repo, "tracked", "main side");
    let before = f.main();
    f.merge_by("first", method).await.unwrap();
    let origin = f.manager.root.path().join("origin.git");
    let origin = origin.to_str().unwrap();
    git(&f.repo, &["init", "-q", "--bare", "-b", "main", origin]);
    git(&f.repo, &["remote", "add", "origin", origin]);
    git(&f.repo, &["push", "-q", "-u", "origin", "main"]);
    let error = f.unmerge("first").await.unwrap_err();
    (format!("{error:#}"), before, f.main())
}

#[tokio::test]
async fn a_pushed_squash_merge_is_reverted_as_one_commit() {
    let (error, _, result) = pushed_refusal(MergeMethod::Squash).await;
    assert!(error.contains(&format!("git revert {result} ")), "{error}");
}

#[tokio::test]
async fn a_pushed_rebase_merge_is_reverted_by_each_commit_it_copied() {
    let (error, before, result) = pushed_refusal(MergeMethod::Rebase).await;
    assert!(
        error.contains(&format!("git revert {before}..{result} ")),
        "{error}"
    );
}

#[tokio::test]
async fn unmerge_refuses_stacked_conflicting_and_pushed_merges_changing_nothing() {
    let f = Fixture::new().await;
    f.add("first", "first").await;
    write_commit(&f.repo, "tracked", "main side");
    f.merge("first").await;
    // A workspace stacked on first's commits.
    let stacked = f
        .manager
        .create_workspace(
            &f.repo_id,
            "stacked".into(),
            Some("first".into()),
            None,
            None,
        )
        .await
        .unwrap();
    write_commit(&stacked.path, "stacked", "stacked");
    f.merge("stacked").await;
    let main = f.main();
    let error = f.unmerge("first").await.unwrap_err();
    assert!(
        error.to_string().contains("later merge of stacked")
            && error.to_string().contains(&format!(
                "shoal unmerge -s {}",
                Selector::from(stacked.number)
            )),
        "{error:#}"
    );
    assert_eq!(f.main(), main);
    f.unmerge("stacked").await.unwrap();

    // A later commit that changes what the merge brought conflicts.
    write_commit(&f.repo, "first", "changed on main");
    let main = f.main();
    let error = f.unmerge("first").await.unwrap_err();
    assert!(error.to_string().contains("nothing changed"), "{error:#}");
    assert_eq!(f.main(), main);
    assert_eq!(git(&f.repo, &["status", "--porcelain"]), "");
    assert!(!f.repo.join(".git/rebase-merge").exists());

    // Once main went to its upstream, only a revert undoes the merge.
    let origin = f.manager.root.path().join("origin.git");
    git(
        &f.repo,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            origin.to_str().unwrap(),
        ],
    );
    git(
        &f.repo,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    git(&f.repo, &["push", "-q", "-u", "origin", "main"]);
    let error = f.unmerge("first").await.unwrap_err();
    assert!(error.to_string().contains("git revert -m 1"), "{error:#}");
    assert_eq!(f.main(), main);
}

#[tokio::test]
async fn unmerge_refuses_to_replay_a_merge_with_changes_of_its_own() {
    let f = Fixture::new().await;
    f.add("first", "first").await;
    let before = f.main();
    f.merge("first").await;
    git(&f.repo, &["switch", "-q", "-c", "side", &before]);
    write_commit(&f.repo, "side", "side");
    git(&f.repo, &["switch", "-q", "main"]);
    git(&f.repo, &["merge", "-q", "--no-ff", "--no-commit", "side"]);
    write_commit(&f.repo, "side", "edited while merging");
    let main = f.main();
    let error = f.unmerge("first").await.unwrap_err();
    assert!(
        error.to_string().contains("changes of its own"),
        "{error:#}"
    );
    assert_eq!(f.main(), main);
}

#[tokio::test]
async fn unmerge_refuses_to_overwrite_an_ignored_file_the_merge_untracked() {
    let f = Fixture::new().await;
    write_commit(&f.repo, "notes", "tracked");
    let first = f.add("first", "first").await;
    git(&first.path, &["rm", "-q", "notes"]);
    write_commit(&first.path, ".gitignore", "notes");
    f.merge("first").await;
    fs::write(f.repo.join("notes"), "kept locally\n").unwrap();
    let main = f.main();
    let error = f.unmerge("first").await.unwrap_err();
    assert!(
        error
            .to_string()
            .contains("overwrite files no checkpoint keeps")
            && error.to_string().contains("notes"),
        "{error:#}"
    );
    assert_eq!(f.main(), main);
    assert_eq!(
        fs::read_to_string(f.repo.join("notes")).unwrap(),
        "kept locally\n"
    );
}

#[tokio::test]
async fn a_pushed_fast_forward_with_merges_is_reverted_by_its_inverse_diff() {
    let f = Fixture::new().await;
    let origin = f.manager.root.path().join("origin.git");
    let origin = origin.to_str().unwrap();
    git(&f.repo, &["init", "-q", "--bare", "-b", "main", origin]);
    git(&f.repo, &["remote", "add", "origin", origin]);
    git(&f.repo, &["push", "-q", "-u", "origin", "main"]);
    let worker = f.add("worker", "feature").await;
    write_commit(&f.repo, "tracked", "main side");
    let before = f.main();
    git(&worker.path, &["merge", "-q", "--no-edit", "main"]);
    f.merge("worker").await;
    git(&f.repo, &["push", "-q", "origin", "main"]);
    let error = f.unmerge("worker").await.unwrap_err();
    let result = f.main();
    assert!(
        error
            .to_string()
            .contains(&format!("git diff {result} {before} | git apply --index")),
        "{error:#}"
    );
}

#[tokio::test]
async fn a_later_merge_editing_nearby_lines_stays_undoable_after_a_replay() {
    let f = Fixture::new().await;
    write_commit(&f.repo, "shared", "one\ntwo\nthree\nfour\nfive");
    let before = f.main();
    for (name, edited) in [
        ("first", "ONE\ntwo\nthree\nfour\nfive"),
        ("second", "one\ntwo\nTHREE\nfour\nfive"),
    ] {
        let workspace = f.add(name, name).await;
        write_commit(&workspace.path, "shared", edited);
    }
    f.merge("first").await;
    f.merge("second").await;
    f.unmerge("first").await.unwrap();
    assert_eq!(
        fs::read_to_string(f.repo.join("shared")).unwrap(),
        "one\ntwo\nTHREE\nfour\nfive\n"
    );
    f.unmerge("second").await.unwrap();
    assert_eq!(f.main(), before);
}

/// Assert that `unmerge` refuses, changing nothing, while another merge of
/// the repository that pushes stands at `state`.
async fn assert_unmerge_waits_for_a_merge_at(state: MergeState) {
    let f = Fixture::new().await;
    f.add("worker", "feature").await;
    f.merge("worker").await;
    let pusher = f.add("pusher", "other").await;
    let (id, repository) = (pusher.id.clone(), f.repo_id.clone());
    (f.manager.store)
        .write(move |tx| {
            crate::merges::tests::record_merge_that_pushes(tx, &id, &repository, state);
            Ok(())
        })
        .await
        .unwrap();
    let main = f.main();

    let refused = f.unmerge("worker").await.unwrap_err();

    let message = format!("{refused:#}");
    let pushing = Selector::from(pusher.number).to_string();
    assert!(
        message.contains(&format!("merge of workspace {pushing} has yet to push")),
        "{message}"
    );
    assert_eq!(f.main(), main);
}

#[tokio::test]
async fn unmerge_refuses_while_a_merge_of_the_repository_pushes() {
    assert_unmerge_waits_for_a_merge_at(MergeState::Pushing).await;
}

#[tokio::test]
async fn unmerge_refuses_while_a_planned_merge_of_the_repository_has_yet_to_push() {
    assert_unmerge_waits_for_a_merge_at(MergeState::Merging).await;
}
