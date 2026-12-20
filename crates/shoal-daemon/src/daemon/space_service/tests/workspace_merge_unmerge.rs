use crate::daemon::scope::Access;
use crate::daemon::scope::Caller;
use shoal_agents::execution_connection::RecordChange;
use shoal_ids::repository_ids::RepositoryId;
use std::{fs, path::PathBuf, sync::Arc};

use crate::{
    daemon::{
        Manager,
        approvals::{DecisionStatus, Specification, Undecided},
        scope,
        test_support::{commit, git, manager, repository},
    },
    forge::items::action::MergeMethod,
    model::{MergeOptions, Unmerged, Workspace},
};
use shoal_daemon_base::operations::fake;
use shoal_protocol::protocol::operations::unmerge::UnmergeStepped;
use shoal_protocol::protocol::operations::{Ended, OperationSpec, Outcome};
use shoal_protocol::space_names::SpaceSelector;

struct Fixture {
    _root: tempfile::TempDir,
    repo: PathBuf,
    manager: Arc<Manager>,
    repo_id: RepositoryId,
}

impl Fixture {
    async fn new() -> Self {
        let (root, manager) = manager().await;
        let repo = repository(root.path(), "repo");
        let repo_id = manager
            .repositories
            .register(repo.to_str().unwrap().into(), None, None)
            .await
            .unwrap()
            .id;
        Self {
            _root: root,
            repo,
            manager,
            repo_id,
        }
    }

    /// A workspace whose branch has one commit writing `file`.
    async fn add(&self, name: &str, file: &str) -> Workspace {
        let workspace = self
            .manager
            .create_workspace(&self.repo_id, name.into(), None, None, None)
            .await
            .unwrap();
        fs::write(workspace.path.join(file), format!("{name}\n")).unwrap();
        commit(&workspace.path, file);
        workspace
    }

    /// Merge the workspace `name` and record it, as a merge execution does.
    async fn merge(&self, name: &str) {
        let _guard = self.manager.gates.lock_git(&self.repo_id).await;
        let options = MergeOptions {
            method: Some(MergeMethod::Merge),
            ..MergeOptions::default()
        };
        let selector = self.manager.named(name).await;
        let plan = self
            .manager
            .spaces
            .prepare_merge(&*self.manager, &selector, &options, Caller::root())
            .await
            .unwrap();
        let merged = crate::git::merge::finish_merge(plan.clone()).await;
        let change = RecordChange::Merge(Box::new(plan));
        self.manager.spaces.update_merge_records(&change).await;
        merged.unwrap();
    }

    /// Start the unmerge of `workspace` as `caller`, and carry it out as
    /// its worker would.
    async fn unmerge_as(&self, workspace: &Workspace, caller: &Caller) -> anyhow::Result<Unmerged> {
        let spec = OperationSpec::Unmerge {
            workspace: SpaceSelector::id(&workspace.id),
        };
        let daemon = self.manager.daemon();
        let starting = (self.manager.spaces).start_operation(&daemon, spec, None, caller);
        let operation = starting.await?;
        let worker = fake::take(&format!("{operation}/1"));
        let stepping = || (self.manager.spaces).step_unmerge(&*self.manager, &worker.order.id);
        while stepping().await? == UnmergeStepped::GoesOn {}
        worker.exit(0);
        let ended = self.manager.operations.ended(&operation).await;
        match ended.expect("the operation is kept") {
            Ended::Succeeded(outcome) => match *outcome {
                Outcome::Unmerged(unmerged) => Ok(unmerged),
                other => anyhow::bail!("the operation ended as another kind's: {other:?}"),
            },
            Ended::Failed(failure) => anyhow::bail!("{failure:?}"),
        }
    }

    fn main(&self) -> String {
        git(&self.repo, &["rev-parse", "main"]).trim().to_owned()
    }
}

#[tokio::test]
async fn an_agents_unmerge_waits_for_approval_of_the_merge_it_undoes() {
    let f = Fixture::new().await;
    let worker = f.add("worker", "feature").await;
    let before = f.main();
    f.merge("worker").await;
    let result = f.main();
    let caller = scope::Caller {
        execution: None,
        space_id: worker.id.clone(),
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    let begin = async || f.unmerge_as(&worker, &caller).await;
    let error = begin().await.expect_err("unmerge needs a decision");
    let pending = error
        .downcast::<Undecided>()
        .expect("an approval request")
        .0;
    assert_eq!(pending.status, DecisionStatus::Pending);
    assert!(
        matches!(&pending.specification, Specification::Unmerge(unmerge) if unmerge.result == result)
    );
    assert_eq!(
        pending.subject(),
        format!("undo the merge of worker at {result} ({result})")
    );
    assert_eq!(f.main(), result);
    f.manager
        .coordination
        .decide_approval(
            &*f.manager,
            pending.number,
            true,
            None,
            Default::default(),
            None,
        )
        .await
        .unwrap();
    let unmerged = begin().await.unwrap();
    assert_eq!(
        (unmerged.commit.as_str(), unmerged.previous_commit.as_str()),
        (before.as_str(), result.as_str())
    );
    assert_eq!(f.main(), before);

    // Merging the same commit again is another merge, which the approval of
    // the first does not cover.
    f.merge("worker").await;
    assert_eq!(f.main(), result);
    let error = begin()
        .await
        .expect_err("the new merge needs its own decision");
    let again = error
        .downcast::<Undecided>()
        .expect("an approval request")
        .0;
    assert_ne!(again.number, pending.number);
    assert_eq!(again.status, DecisionStatus::Pending);
}
