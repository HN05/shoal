use crate::daemon::scope::Access;
use crate::daemon::scope::Caller;
use shoal_agents::execution_connection::RecordChange;
use shoal_ids::repository_ids::RepositoryId;
use std::{fs, path::PathBuf, sync::Arc};

use crate::{
    daemon::{
        Manager,
        approvals::{DecisionStatus, Specification, Undecided},
        executions::{ExecutionKind, ExecutionRequest},
        scope,
        test_support::{commit, git, manager, repository},
    },
    forge::items::action::MergeMethod,
    model::{MergeOptions, Unmerged, Workspace},
};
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

    /// Undo the workspace `name`'s latest merge and update the records, as
    /// an unmerge execution does.
    async fn unmerge(&self, name: &str) -> anyhow::Result<Unmerged> {
        let _guard = self.manager.gates.lock_git(&self.repo_id).await;
        let plan = self
            .manager
            .spaces
            .prepare_unmerge(&*self.manager, &self.manager.named(name).await)
            .await?;
        let unmerged = crate::git::unmerge::finish_unmerge(plan.clone()).await;
        let change = RecordChange::Unmerge(Box::new(plan));
        self.manager.spaces.update_merge_records(&change).await;
        unmerged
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
    let begin = async || {
        f.manager
            .agents
            .begin_execution_placed(
                &*f.manager,
                &SpaceSelector::id(&worker.id),
                None,
                ExecutionKind::Unmerge,
                &caller,
                ExecutionRequest::default(),
            )
            .await
    };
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
    let started = begin().await.unwrap();
    let plan = started.plan.unmerge.as_ref().unwrap();
    assert_eq!(
        (plan.previous.as_str(), plan.tip.as_str()),
        (before.as_str(), result.as_str())
    );
    f.manager
        .agents
        .finish_execution(
            &*f.manager,
            started.plan.id.clone(),
            ExecutionKind::Unmerge,
            Some(1),
        )
        .await
        .unwrap();
    drop(started);

    // Merging the same commit again is another merge, which the approval of
    // the first does not cover.
    f.unmerge("worker").await.unwrap();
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
