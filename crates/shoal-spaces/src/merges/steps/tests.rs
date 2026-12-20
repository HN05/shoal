use std::path::Path;
use std::time::Duration;

use std::sync::Arc;

use shoal_core::test_support::{commit, commit_as, git, git_with_identity};
use shoal_daemon_base::claims::Claims;
use shoal_daemon_base::operations::fake::{self, Fake};
use shoal_daemon_base::operations::supervision::worker_id;
use shoal_daemon_base::signals::Signals;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::protocol::operations::merge::{MergeAction, MergeEvent};
use shoal_protocol::protocol::operations::{Ended, OperationSpec, Outcome};
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::CommitId;

use crate::forge::items::action::MergeMethod;
use crate::merges::operation;
use crate::merges::record::{MergeState, PlannedMerge};
use crate::model::{MergeOptions, MergePush, MergedBranch, PulledBranch, Workspace};
use crate::scope::Caller;
use crate::stand_in::Fixture;

/// A generous guard against a hang; no test waits this long when it passes.
const HANG: Duration = Duration::from_secs(60);

/// A workspace with a commit of its own, whose repository's `main` was
/// pushed to `origin`, a bare clone.
struct Merged {
    manager: Fixture,
    workspace: Workspace,
    repo: std::path::PathBuf,
}

impl Merged {
    async fn new() -> Self {
        let manager = Fixture::new().await;
        let repository = manager.repository("repo").await;
        let repo = repository.path.clone();
        let origin = repo.with_file_name("origin.git");
        git(
            &repo,
            &["clone", "-q", "--bare", ".", origin.to_str().unwrap()],
        );
        git(
            &repo,
            &["remote", "add", "origin", origin.to_str().unwrap()],
        );
        git(&repo, &["fetch", "-q", "origin"]);
        let workspace =
            (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
                .await
                .unwrap();
        std::fs::write(workspace.path.join("feature"), "work\n").unwrap();
        commit(&workspace.path, "feature");
        Self {
            manager,
            workspace,
            repo,
        }
    }

    /// Ask for the merge of the workspace, returning its operation.
    async fn start(&self) -> String {
        let spec = OperationSpec::Merge {
            workspace: SpaceSelector::id(&self.workspace.id),
            options: MergeOptions::default(),
        };
        (self.manager.spaces)
            .start_operation(&self.manager.daemon(), spec, None, Caller::root())
            .await
            .unwrap()
    }

    fn head(&self, path: &Path, rev: &str) -> CommitId {
        git(path, &["rev-parse", rev]).trim().into()
    }

    /// What a merge execution of the workspace's branch into `main` plans,
    /// pushing to `origin` with `push`.
    fn plan(&self, push: bool) -> PlannedMerge {
        self.plan_by(MergeMethod::Merge, push)
    }

    /// [`Self::plan`] by `method`.
    fn plan_by(&self, method: MergeMethod, push: bool) -> PlannedMerge {
        let main = self.head(&self.repo, "main");
        PlannedMerge {
            branch: "topic".into(),
            source: self.head(&self.workspace.path, "HEAD"),
            method,
            default_refresh: PulledBranch {
                branch: "main".into(),
                repository_id: self.workspace.repository_id().clone(),
                previous_commit: main.clone(),
                commit: main,
                updated: false,
                skipped: None,
            },
            push: push.then(|| MergePush {
                remote: "origin".to_owned(),
                reference: "refs/heads/main".to_owned(),
            }),
        }
    }

    /// Record `plan` for the merge execution of `worker`, as a merge
    /// execution's registration does.
    async fn record(&self, worker: &Fake, plan: &PlannedMerge) {
        let (worker, plan) = (worker.order.id.clone(), plan.clone());
        let workspace = self.workspace.id.clone();
        (self.manager.store)
            .write(move |tx| operation::plan(tx, &worker, &workspace, &plan))
            .await
            .unwrap();
    }

    /// Fast-forward `main` to the workspace's branch, as the merge
    /// execution does, and return what it merged.
    fn land(&self, plan: &PlannedMerge) -> MergedBranch {
        git(&self.repo, &["merge", "-q", "--ff-only", "topic"]);
        plan.landed_at(&self.workspace.id, self.head(&self.repo, "main"))
    }

    /// Copy the workspace's change onto `main` by `method`, which makes a
    /// commit of its own, as a squash or rebase merge does.
    fn land_copied(&self, method: MergeMethod) {
        match method {
            MergeMethod::Squash => {
                git(&self.repo, &["merge", "-q", "--squash", "topic"]);
                git_with_identity(&self.repo, &["commit", "-q", "-m", "Squash topic"]);
            }
            MergeMethod::Rebase => {
                git_with_identity(&self.repo, &["cherry-pick", "topic"]);
            }
            MergeMethod::Merge => {
                git_with_identity(&self.repo, &["merge", "-q", "--no-edit", "topic"]);
            }
        }
    }

    /// Release the claims of the fixture's daemon run, as the startup of
    /// the next run does, then resume the merges it left.
    async fn restart(&self) {
        let next_run = Claims::new(self.manager.store.clone(), Arc::new(Signals::default()));
        next_run.release_earlier_runs().await.unwrap();
        self.manager
            .spaces
            .resume_merges(&self.manager.daemon())
            .await;
    }

    /// The worker the merge now records, which a fake worker holds.
    fn recorded_worker(&self) -> Option<String> {
        let merges = operation::all(&self.manager.store.state()).unwrap();
        merges
            .first()
            .and_then(|merging| merging.record.worker.clone())
    }

    fn standing(&self) -> Option<MergeState> {
        let merges = operation::all(&self.manager.store.state()).unwrap();
        merges.first().map(|merging| merging.state)
    }

    async fn worker(&self, operation: &str, number: u64) -> Fake {
        let entry = self.manager.spaces.operations.get(operation).unwrap();
        let mut changed = entry.watch();
        let id = format!("{operation}/{number}");
        let started = async {
            loop {
                if let Some(worker) = fake::try_take(&id) {
                    return worker;
                }
                changed.changed().await.unwrap();
            }
        };
        (tokio::time::timeout(HANG, started).await).expect("the operation started no such worker")
    }

    async fn step(&self, worker: &Fake, event: MergeEvent) -> MergeAction {
        let daemon = self.manager.daemon();
        let stepping = (self.manager.spaces).step_merge(&*daemon, worker.order.id.clone(), event);
        stepping.await.unwrap()
    }

    async fn ended(&self, operation: &str) -> MergedBranch {
        let ended = self.manager.spaces.operations.ended(operation);
        let ended = (tokio::time::timeout(HANG, ended).await)
            .expect("the operation went on")
            .expect("the operation is kept");
        let Ended::Succeeded(outcome) = ended else {
            panic!("the merge failed: {ended:?}");
        };
        let Outcome::Merged(merged) = *outcome else {
            panic!("the operation ended as another kind's");
        };
        merged
    }
}

#[tokio::test]
async fn a_merge_whose_worker_is_lost_after_it_landed_ends_without_merging_again() {
    let f = Merged::new().await;
    let operation = f.start().await;
    let first = f.worker(&operation, 1).await;
    let action = f.step(&first, MergeEvent::Begun).await;
    assert!(matches!(action, MergeAction::Merge), "{action:?}");
    let plan = f.plan(false);
    f.record(&first, &plan).await;
    let landed = f.land(&plan);

    first.exit(1);

    let merged = f.ended(&operation).await;
    assert_eq!(merged.commit, landed.commit);
    assert!(fake::try_take(&format!("{operation}/2")).is_none());
    assert_eq!(f.standing(), None);
}

#[tokio::test]
async fn a_merge_whose_worker_is_lost_before_it_landed_merges_in_the_replacement() {
    let f = Merged::new().await;
    let operation = f.start().await;
    let first = f.worker(&operation, 1).await;
    f.step(&first, MergeEvent::Begun).await;
    let plan = f.plan(false);
    f.record(&first, &plan).await;
    first.exit(1);

    let second = f.worker(&operation, 2).await;
    let repeated = f.step(&second, MergeEvent::Begun).await;
    assert!(matches!(repeated, MergeAction::Merge), "{repeated:?}");
    f.record(&second, &plan).await;
    let landed = Box::new(f.land(&plan));
    let end = f.step(&second, MergeEvent::Merged { merged: landed }).await;
    second.exit(0);

    assert!(matches!(end, MergeAction::End), "{end:?}");
    assert_eq!(f.ended(&operation).await.commit, f.head(&f.repo, "main"));
}

#[tokio::test]
async fn a_merge_whose_worker_is_lost_after_the_remote_took_its_push_ends_pushed() {
    let f = Merged::new().await;
    let operation = f.start().await;
    let first = f.worker(&operation, 1).await;
    f.step(&first, MergeEvent::Begun).await;
    let plan = f.plan(true);
    f.record(&first, &plan).await;
    let landed = Box::new(f.land(&plan));
    let push = f.step(&first, MergeEvent::Merged { merged: landed }).await;
    let MergeAction::Push { path, push, commit } = push else {
        panic!("the merge took {push:?} after it merged");
    };
    assert_eq!(f.standing(), Some(MergeState::Pushing));
    crate::git::merge::push_merge(&path, &push, &commit)
        .await
        .unwrap();

    first.exit(1);

    let merged = f.ended(&operation).await;
    assert_eq!(
        (merged.commit, merged.pushed_to.as_deref()),
        (commit, Some("origin"))
    );
    assert!(fake::try_take(&format!("{operation}/2")).is_none());
}

#[tokio::test]
async fn a_cancelled_merge_ends_failed_once_its_worker_is_lost() {
    let f = Merged::new().await;
    let operation = f.start().await;
    let first = f.worker(&operation, 1).await;
    f.step(&first, MergeEvent::Begun).await;
    let interrupts = f.manager.spaces.cancel_merge(&operation).await.unwrap();
    assert_eq!(interrupts, Some(true));
    f.manager
        .spaces
        .operations
        .get(&operation)
        .unwrap()
        .interrupt();

    first.exit(1);

    let ended = f.manager.spaces.operations.ended(&operation);
    let ended = tokio::time::timeout(HANG, ended).await.unwrap().unwrap();
    let Ended::Failed(failure) = ended else {
        panic!("the cancelled merge went on to its end");
    };
    let message = failure.message().unwrap_or_default();
    assert!(message.contains("cancelled"), "{message}");
    assert_eq!(f.standing(), None);
}

/// Merge by `method`, which copies the change onto a `main` that moved on,
/// then lose the worker before it reports: the replacement pushes the
/// merge the default branch holds without merging again.
async fn a_lost_report_after_a_copying_merge_goes_on_to_the_push(method: MergeMethod) {
    let f = Merged::new().await;
    std::fs::write(f.repo.join("other"), "other\n").unwrap();
    commit_as(&f.repo, "other", "Other work");
    let operation = f.start().await;
    let first = f.worker(&operation, 1).await;
    f.step(&first, MergeEvent::Begun).await;
    let plan = f.plan_by(method, true);
    f.record(&first, &plan).await;
    f.land_copied(method);

    first.exit(1);

    let second = f.worker(&operation, 2).await;
    let next = f.step(&second, MergeEvent::Begun).await;
    let MergeAction::Push { commit, .. } = next else {
        panic!("the replacement took {next:?}");
    };
    assert_eq!(commit, f.head(&f.repo, "main"));
    assert_eq!(f.standing(), Some(MergeState::Pushing));
}

#[tokio::test]
async fn a_lost_report_after_a_squash_goes_on_to_the_push() {
    a_lost_report_after_a_copying_merge_goes_on_to_the_push(MergeMethod::Squash).await;
}

#[tokio::test]
async fn a_lost_report_after_a_rebase_goes_on_to_the_push() {
    a_lost_report_after_a_copying_merge_goes_on_to_the_push(MergeMethod::Rebase).await;
}

#[tokio::test]
async fn a_restart_resumes_an_unlanded_merge_with_a_new_worker() {
    let f = Merged::new().await;
    let first = f.start().await;
    let worker = f.worker(&first, 1).await;
    f.step(&worker, MergeEvent::Begun).await;
    f.record(&worker, &f.plan(false)).await;

    f.restart().await;

    let resumed = f.recorded_worker().expect("the resumed merge has a worker");
    let operation = worker_id(&resumed).unwrap().0.to_owned();
    assert_ne!(operation, first);
    let started = fake::take(&operation);
    let daemon = f.manager.daemon();
    let earlier = worker.order.id.clone();
    let refused = (f.manager.spaces).step_merge(&*daemon, earlier, MergeEvent::Begun);
    assert!(refused.await.is_err(), "the earlier run's worker was heard");
    let repeated = f.step(&started, MergeEvent::Begun).await;
    assert!(matches!(repeated, MergeAction::Merge), "{repeated:?}");
    assert_eq!(f.standing(), Some(MergeState::Merging));
}

#[tokio::test]
async fn a_restart_ends_a_published_merge_and_tells_the_user() {
    let f = Merged::new().await;
    let operation = f.start().await;
    let worker = f.worker(&operation, 1).await;
    f.step(&worker, MergeEvent::Begun).await;
    let plan = f.plan(true);
    f.record(&worker, &plan).await;
    let landed = Box::new(f.land(&plan));
    let MergeAction::Push { path, push, commit } =
        f.step(&worker, MergeEvent::Merged { merged: landed }).await
    else {
        panic!("the merge did not move to its push");
    };
    crate::git::merge::push_merge(&path, &push, &commit)
        .await
        .unwrap();

    f.restart().await;

    assert_eq!(f.standing(), None);
    let notifications = f
        .manager
        .spaces
        .notifications
        .list(true, 100)
        .await
        .unwrap();
    let ended = notifications
        .iter()
        .find(|notification| notification.kind == AlertKind::MergeEnded)
        .expect("nobody heard how the resumed merge ended");
    assert!(ended.message.contains("merged"), "{}", ended.message);
}
