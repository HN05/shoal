use crate::daemon::scope::Access;
use crate::{
    daemon::{
        Manager,
        approvals::proposals::PR,
        scope::Caller,
        test_support::{chat, commit, manager, repository, working_below},
    },
    forge::items::create::NewPull,
    model::Workspace,
};
use shoal_core::test_support::stalls::guard;
use shoal_daemon_base::operations::fake::{self, Fake};
use shoal_links::pushes::branch_push;
use shoal_protocol::links::approved_push::{
    ApprovedPushAction,
    ApprovedPushEvent::{self, Begun, Pushed},
};
use shoal_protocol::protocol::operations::{Ended, Failure, OperationSpec, Outcome};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    approvals::{ApprovalRequest, DecisionStatus, PushSpecification, Target},
    links::PushOutcome,
};
use shoal_refs::CommitId;
use shoal_store::operations::OperationId;
use shoal_store::test_support::refusals::Refusal;

/// A workspace whose repository holds its agents' pushes back, and its
/// agent as a scoped caller.
async fn setup() -> (
    tempfile::TempDir,
    std::sync::Arc<Manager>,
    Workspace,
    Caller,
) {
    setup_with("propose").await
}

/// A workspace whose repository sets `[permissions] push` to `push`.
async fn setup_with(
    push: &str,
) -> (
    tempfile::TempDir,
    std::sync::Arc<Manager>,
    Workspace,
    Caller,
) {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    std::fs::write(
        workspace.path.join(".shoal.toml"),
        format!("[permissions]\npush = '{push}'\n"),
    )
    .unwrap();
    commit(&workspace.path, ".shoal.toml");
    let caller = Caller {
        space_id: workspace.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    (root, manager, workspace, caller)
}

async fn branch(workspace: &Workspace) -> PushSpecification {
    branch_push(workspace, None).await.unwrap()
}

/// The push an approval started in `operation`, as the test plays its
/// worker.
struct Push {
    id: OperationId,
    worker: Fake,
}

impl Push {
    fn of(operation: &str) -> Self {
        Self::playing(fake::take(operation))
    }

    fn playing(worker: Fake) -> Self {
        let OperationSpec::Push { push } = worker.order.spec else {
            panic!("the operation carries out an approved push");
        };
        Self {
            id: push.into(),
            worker,
        }
    }

    /// The worker of the attempt `attempt`, once the registry started it.
    async fn attempt(manager: &Manager, operation: &str, attempt: u64) -> Self {
        let entry = manager.operations.get(operation).unwrap();
        let mut changed = entry.watch();
        let id = format!("{operation}/{attempt}");
        loop {
            if let Some(worker) = fake::try_take(&id) {
                return Self::playing(worker);
            }
            guard("the next change", changed.changed()).await.unwrap();
        }
    }

    async fn step(
        &self,
        manager: &std::sync::Arc<Manager>,
        event: ApprovedPushEvent,
    ) -> anyhow::Result<ApprovedPushAction> {
        let worker = self.worker.order.id.clone();
        (manager.links)
            .step_approved_push(&**manager, self.id, worker, event)
            .await
    }
}

fn rejected() -> ApprovedPushEvent {
    ApprovedPushEvent::Failed {
        failure: Failure::PushFailed {
            message: "rejected".to_owned(),
        },
    }
}

async fn decided(manager: &Manager, operation: &str) -> ApprovalRequest {
    let ended = manager.operations.ended(operation).await.unwrap();
    let Ended::Succeeded(outcome) = ended else {
        panic!("{ended:?}");
    };
    let Outcome::Decided(request) = *outcome else {
        panic!("an approved push ends with its decided request");
    };
    *request
}

fn proposed(outcome: PushOutcome) -> ApprovalRequest {
    match outcome {
        PushOutcome::Proposed(proposed) => *proposed.proposed,
        PushOutcome::Direct => panic!("expected the push to wait for approval"),
    }
}

#[tokio::test]
async fn only_scoped_pushes_wait_where_the_repository_asks() {
    let (_root, manager, workspace, caller) = setup().await;
    let push = branch(&workspace).await;
    let outcome = manager
        .links
        .request_push(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            push.clone(),
            Caller::root(),
        )
        .await
        .unwrap();
    assert!(matches!(outcome, PushOutcome::Direct));

    let request = proposed(
        manager
            .links
            .request_push(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                push.clone(),
                &caller,
            )
            .await
            .unwrap(),
    );
    assert_eq!(request.target, Target::Push);
    assert_eq!(request.name, "refs/heads/worker");
    let subject = request.subject();
    assert!(
        subject.contains(push.commit.as_ref().map(CommitId::as_str).unwrap()),
        "{subject}"
    );
    // Pushing the same again names the same request.
    let again = proposed(
        manager
            .links
            .request_push(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                push.clone(),
                &caller,
            )
            .await
            .unwrap(),
    );
    assert_eq!(again.key, request.key);
    // A pending push keeps the workspace from unattended removal.
    assert!(
        manager
            .coordination
            .has_pending_push(&workspace.id)
            .await
            .unwrap()
    );

    // A newer commit replaces it, and the old request stays outdated.
    std::fs::write(workspace.path.join("tracked"), "changed\n").unwrap();
    commit(&workspace.path, "tracked");
    let newer = proposed(
        manager
            .links
            .request_push(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                branch(&workspace).await,
                &caller,
            )
            .await
            .unwrap(),
    );
    assert_ne!(newer.key, request.key);
    let old = manager
        .coordination
        .approval_by_key(&request.key)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(old.status, DecisionStatus::Outdated);
}

#[tokio::test]
async fn a_pr_proposal_that_pushes_takes_the_place_of_its_push_request() {
    let (_root, manager, workspace, caller) = setup().await;
    let push = branch(&workspace).await;
    let separate = proposed(
        manager
            .links
            .request_push(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                push.clone(),
                &caller,
            )
            .await
            .unwrap(),
    );
    let pull = NewPull {
        title: "Fix".into(),
        head: workspace.branch().cloned().unwrap(),
        ..NewPull::default()
    };
    let commit = push.commit.clone().unwrap();
    let pull = manager
        .links
        .propose_pull(
            &*manager,
            &workspace,
            pull,
            commit.clone(),
            Some(push.clone()),
            Default::default(),
        )
        .await
        .unwrap()
        .proposed;
    assert_eq!(pull.name, PR);
    let subject = pull.subject();
    assert!(
        subject.contains("Fix") && subject.contains(commit.as_str()),
        "{subject}"
    );
    let retired = manager
        .coordination
        .approval_by_key(&separate.key)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(retired.status, DecisionStatus::Outdated);
    // Pushing the branch again while the PR waits names the PR's request.
    let again = proposed(
        manager
            .links
            .request_push(&*manager, &SpaceSelector::id(&workspace.id), push, &caller)
            .await
            .unwrap(),
    );
    assert_eq!(again.key, pull.key);
}

async fn proposed_push(
    manager: &Manager,
    workspace: &Workspace,
    caller: &Caller,
) -> ApprovalRequest {
    proposed(
        manager
            .links
            .request_push(
                manager,
                &SpaceSelector::id(&workspace.id),
                branch(workspace).await,
                caller,
            )
            .await
            .unwrap(),
    )
}

#[tokio::test]
async fn a_general_operation_request_cannot_start_a_push() {
    let (_root, manager, workspace, caller) = setup().await;
    let request = proposed_push(&manager, &workspace, &caller).await;
    assert!(request.pending_push().is_some());
    let spec = OperationSpec::Push { push: 1 };
    let error = manager
        .spaces
        .start_operation(&manager.daemon(), spec, None, &caller)
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("push starts with its own request"),
        "{error}"
    );
    assert!(!manager.operations.runs_in(&workspace.id));
}

#[tokio::test]
async fn a_failed_push_record_starts_no_worker() {
    let (_root, manager, workspace, caller) = setup().await;
    let request = proposed_push(&manager, &workspace, &caller).await;
    Refusal::of(&["access_requests"], "worker record failed")
        .impose_in(&manager.store)
        .await
        .unwrap();
    let error = manager
        .coordination
        .decide_approval(
            &*manager,
            request.number,
            true,
            None,
            Default::default(),
            None,
        )
        .await
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("worker record failed"),
        "{error:#}"
    );
    assert!(!manager.operations.runs_in(&workspace.id));
}

#[tokio::test]
async fn a_failed_worker_start_releases_the_push_for_another_approval() {
    let (_root, manager, workspace, caller) = setup().await;
    let request = proposed_push(&manager, &workspace, &caller).await;
    let approve = || {
        manager.coordination.decide_approval(
            &*manager,
            request.number,
            true,
            None,
            Default::default(),
            None,
        )
    };
    manager.operations.fail_next_start();
    let error = approve().await.unwrap_err();
    assert!(
        format!("{error:#}").contains("failed to start"),
        "{error:#}"
    );
    assert!(!manager.operations.runs_in(&workspace.id));
    let pending = manager
        .coordination
        .approval_by_key(&request.key)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(pending.status, DecisionStatus::Pending);
    assert_eq!(pending.operation, None);

    let retry = approve().await.unwrap();
    let stored = manager
        .coordination
        .approval_by_key(&request.key)
        .await
        .unwrap()
        .unwrap();
    let worker = fake::take(retry.operation.as_ref().unwrap());
    assert!(matches!(worker.order.spec, OperationSpec::Push { .. }));
    assert_eq!(stored.operation, retry.operation);
}

#[tokio::test]
async fn approving_a_push_runs_it_and_its_end_decides_the_request() {
    let (_root, manager, workspace, caller) = setup().await;
    let request = proposed_push(&manager, &workspace, &caller).await;
    let approve = || {
        manager.coordination.decide_approval(
            &*manager,
            request.number,
            true,
            None,
            Default::default(),
            None,
        )
    };
    let running = approve().await.unwrap();
    assert_eq!(running.status, DecisionStatus::Pending);
    assert!(running.operation.is_some());
    // The push lands whatever happens to the request, so nothing else
    // decides, withdraws or replaces it while the push runs.
    assert!(approve().await.is_err());
    let denied = manager.coordination.decide_approval(
        &*manager,
        request.number,
        false,
        None,
        Default::default(),
        None,
    );
    assert!(denied.await.is_err());
    let selected = SpaceSelector::id(&workspace.id);
    let withdrawn = manager
        .coordination
        .withdraw_approval(&*manager, &selected, request.number);
    assert!(withdrawn.await.is_err());
    std::fs::write(workspace.path.join("tracked"), "changed\n").unwrap();
    commit(&workspace.path, "tracked");
    let selected = SpaceSelector::id(&workspace.id);
    let replaced =
        manager
            .links
            .request_push(&*manager, &selected, branch(&workspace).await, &caller);
    assert!(replaced.await.is_err());

    // Only the worker the record names takes the push's steps.
    let operation = running.operation.unwrap();
    let push = Push::of(&operation);
    let stale = (manager.links).step_approved_push(&*manager, push.id, "lost".into(), Begun);
    assert!(stale.await.is_err());
    let next = push.step(&manager, Begun).await.unwrap();
    assert!(matches!(next, ApprovedPushAction::Push { .. }), "{next:?}");
    let end = push.step(&manager, Pushed).await.unwrap();
    assert!(matches!(end, ApprovedPushAction::End), "{end:?}");
    push.worker.exit(0);
    let decided = decided(&manager, &operation).await;
    assert_eq!(decided.status, DecisionStatus::Approved);
    assert!(
        manager
            .coordination
            .approval_by_key(&request.key)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        manager
            .agents
            .agent_messages(&*manager, &manager.named("worker").await)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn a_failed_push_leaves_its_request_to_approve_again() {
    let (_root, manager, workspace, caller) = setup().await;
    let request = proposed(
        manager
            .links
            .request_push(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                branch(&workspace).await,
                &caller,
            )
            .await
            .unwrap(),
    );
    let approve = || {
        manager.coordination.decide_approval(
            &*manager,
            request.number,
            true,
            None,
            Default::default(),
            None,
        )
    };
    let stored = || async {
        (manager.coordination.approval_by_key(&request.key).await)
            .unwrap()
            .unwrap()
    };
    let first = approve().await.unwrap().operation.unwrap();
    let push = Push::of(&first);
    push.step(&manager, Begun).await.unwrap();
    let end = push.step(&manager, rejected()).await.unwrap();
    assert!(matches!(end, ApprovedPushAction::End), "{end:?}");
    let (first_push, stale) = (push.id, push.worker.order.id.clone());
    push.worker.exit(0);
    let kept = stored().await;
    assert_eq!(kept.status, DecisionStatus::Pending);
    assert!(kept.operation.is_none());
    let Some(Ended::Failed(failure)) = manager.operations.ended(&first).await else {
        panic!("a rejected push fails");
    };
    assert!(matches!(failure, Failure::PushFailed { .. }), "{failure:?}");

    // The first push's worker no longer speaks for the request, whose
    // approval again started another push.
    let second = approve().await.unwrap().operation.unwrap();
    let late = (manager.links).step_approved_push(&*manager, first_push, stale, Pushed);
    let late = late.await;
    assert!(late.is_err(), "{late:?}");
    let kept = stored().await;
    assert_eq!(kept.status, DecisionStatus::Pending);
    assert_eq!(kept.operation, Some(second));
}

#[tokio::test]
async fn an_exit_that_waits_keeps_an_approved_push_pending() {
    let (_root, manager, workspace, caller) = setup().await;
    let selected = SpaceSelector::id(&workspace.id);
    let requested =
        manager
            .links
            .request_push(&*manager, &selected, branch(&workspace).await, &caller);
    let request = proposed(requested.await.unwrap());
    let approve = || {
        manager.coordination.decide_approval(
            &*manager,
            request.number,
            true,
            None,
            Default::default(),
            None,
        )
    };
    let held = manager.gates.hold_back(crate::protocol::Exit::Restart);
    let error = approve().await.unwrap_err();
    assert!(
        error
            .downcast_ref::<crate::daemon::gates::Exiting>()
            .is_some()
    );
    let kept = manager
        .coordination
        .approval_by_key(&request.key)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(kept.status, DecisionStatus::Pending);
    assert!(kept.operation.is_none());
    drop(held);
    assert!(approve().await.unwrap().operation.is_some());
}

#[tokio::test]
async fn approving_a_push_of_a_branch_that_moved_outdates_it() {
    let (_root, manager, workspace, caller) = setup().await;
    let request = proposed(
        manager
            .links
            .request_push(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                branch(&workspace).await,
                &caller,
            )
            .await
            .unwrap(),
    );
    std::fs::write(workspace.path.join("tracked"), "changed\n").unwrap();
    commit(&workspace.path, "tracked");
    manager
        .coordination
        .decide_approval(
            &*manager,
            request.number,
            true,
            None,
            Default::default(),
            None,
        )
        .await
        .unwrap_err();
    let outdated = manager
        .coordination
        .approval_by_key(&request.key)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(outdated.status, DecisionStatus::Outdated);
    assert!(outdated.operation.is_none());
    assert_eq!(
        manager
            .agents
            .agent_messages(&*manager, &manager.named("worker").await)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn deny_refuses_scoped_pushes_and_lets_the_user_push() {
    let (root, manager, workspace, caller) = setup_with("deny").await;
    let remote = root.path().join("remote.git");
    crate::daemon::test_support::git(root.path(), &["init", "-q", "--bare", "remote.git"]);
    crate::daemon::test_support::git(
        &workspace.path,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    let push = branch(&workspace).await;
    let selected = SpaceSelector::id(&workspace.id);
    let requested = manager
        .links
        .request_push(&*manager, &selected, push.clone(), &caller);
    assert!(requested.await.is_err());
    let held = manager
        .links
        .branch_push_held(&*manager, &workspace, &caller);
    assert!(held.await.is_err());
    let outcome = manager
        .links
        .request_push(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            push,
            Caller::root(),
        )
        .await
        .unwrap();
    assert!(matches!(outcome, PushOutcome::Direct));
    assert!(
        !manager
            .links
            .branch_push_held(&*manager, &workspace, Caller::root())
            .await
            .unwrap()
    );
    assert!(
        manager
            .coordination
            .approval_requests(&*manager, None)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_parent_approves_a_push_only_with_its_own_push_permission() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let config = "[modes.worker.permissions]\npush = 'propose'\n";
    (manager.write_local_config(&repo.id, Some(config.into())))
        .await
        .unwrap();
    let top = chat(&manager, "top", "chat", Some(&repo), None).await;
    let worker = working_below(&manager, &repo, "worker", &top.id, "worker").await;
    let child = working_below(&manager, &repo, "child", &worker.id, "worker").await;
    let caller = Caller {
        space_id: child.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    let selected = SpaceSelector::id(&child.id);
    let outcome = manager
        .links
        .request_push(&*manager, &selected, branch(&child).await, &caller);
    let request = proposed(outcome.await.unwrap());
    let decider = |number| {
        let manager = manager.clone();
        async move {
            let request = manager
                .links
                .approval_request(number)
                .await
                .unwrap()
                .unwrap();
            (request.decider, request.status)
        }
    };
    // The worker proposes its own pushes, so the request goes past it to
    // the chat, which pushes directly.
    assert_eq!(
        decider(request.number).await,
        (Some(top.id.clone()), DecisionStatus::Pending)
    );
    let deciding = Caller::of_space(worker.id.clone());
    let approved = manager.coordination.decide_routed_approval(
        &*manager,
        &deciding,
        request.number,
        true,
        None,
        Default::default(),
    );
    assert!(approved.await.is_err());

    // The chat pushes directly, so it approves as the user would.
    let running = manager
        .coordination
        .decide_routed_approval(
            &*manager,
            &Caller::of_space(top.id.clone()),
            request.number,
            true,
            None,
            Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(running.status, DecisionStatus::Pending);
    assert!(running.operation.is_some());
}

/// An approved push of the workspace's branch, its operation and the
/// request's key.
async fn approved_push(
    manager: &std::sync::Arc<Manager>,
    workspace: &Workspace,
    caller: &Caller,
) -> (String, String) {
    let request = proposed_push(manager, workspace, caller).await;
    let running = manager
        .coordination
        .decide_approval(
            &**manager,
            request.number,
            true,
            None,
            Default::default(),
            None,
        )
        .await
        .unwrap();
    (running.operation.unwrap(), request.key)
}

#[tokio::test]
async fn a_lost_worker_s_replacement_finishes_the_push_under_its_operation() {
    let (_root, manager, workspace, caller) = setup().await;
    let (operation, key) = approved_push(&manager, &workspace, &caller).await;
    let lost = Push::of(&operation);
    lost.step(&manager, Begun).await.unwrap();
    let stale = lost.worker.order.id.clone();
    lost.worker.exit(1);

    let replacement = Push::attempt(&manager, &operation, 2).await;
    let late = (manager.links).step_approved_push(&*manager, replacement.id, stale, Pushed);
    assert!(late.await.is_err());
    let next = replacement.step(&manager, Begun).await.unwrap();
    assert!(matches!(next, ApprovedPushAction::Push { .. }), "{next:?}");
    replacement.step(&manager, Pushed).await.unwrap();
    replacement.worker.exit(0);

    assert_eq!(
        decided(&manager, &operation).await.status,
        DecisionStatus::Approved
    );
    let gone = manager.coordination.approval_by_key(&key).await.unwrap();
    assert!(gone.is_none(), "{gone:?}");
}

#[tokio::test]
async fn a_cancel_before_the_push_lands_leaves_the_request_to_its_decider() {
    let (_root, manager, workspace, caller) = setup().await;
    let (operation, key) = approved_push(&manager, &workspace, &caller).await;
    let push = Push::of(&operation);
    push.step(&manager, Begun).await.unwrap();

    let cancelled = manager
        .links
        .cancel_approved_push(&operation)
        .await
        .unwrap();
    assert_eq!(cancelled, Some(true));
    let end = push.step(&manager, rejected()).await.unwrap();
    assert!(matches!(end, ApprovedPushAction::End), "{end:?}");
    push.worker.exit(0);

    let Some(Ended::Failed(failure)) = manager.operations.ended(&operation).await else {
        panic!("a cancelled push fails");
    };
    let message = failure.message().unwrap();
    assert!(message.contains("was cancelled"), "{message}");
    let kept = manager.coordination.approval_by_key(&key).await.unwrap();
    let kept = kept.unwrap();
    assert_eq!(kept.status, DecisionStatus::Pending);
    assert!(kept.operation.is_none());
}

#[tokio::test]
async fn a_cancelled_push_s_replacement_finds_the_push_its_lost_worker_landed() {
    let (_root, manager, workspace, caller) = setup().await;
    let (operation, _) = approved_push(&manager, &workspace, &caller).await;
    let lost = Push::of(&operation);
    lost.step(&manager, Begun).await.unwrap();
    let cancelled = manager
        .links
        .cancel_approved_push(&operation)
        .await
        .unwrap();
    assert_eq!(cancelled, Some(true));
    lost.worker.exit(1);

    let replacement = Push::attempt(&manager, &operation, 2).await;
    let next = replacement.step(&manager, Begun).await.unwrap();
    assert!(matches!(next, ApprovedPushAction::Check { .. }), "{next:?}");
    replacement.step(&manager, Pushed).await.unwrap();
    replacement.worker.exit(0);

    assert_eq!(
        decided(&manager, &operation).await.status,
        DecisionStatus::Approved
    );
}

#[tokio::test]
async fn a_restarted_daemon_resumes_the_push_under_a_new_operation() {
    let (_root, manager, workspace, caller) = setup().await;
    let (operation, key) = approved_push(&manager, &workspace, &caller).await;
    Push::of(&operation).step(&manager, Begun).await.unwrap();

    let reopened = crate::daemon::test_support::overload::restart(&manager).await;
    reopened.claims.release_earlier_runs().await.unwrap();
    let recorded = reopened.links.recorded_push_approvals().unwrap();
    reopened
        .coordination
        .forget_earlier_pushes(recorded)
        .await
        .unwrap();
    let kept = reopened.coordination.approval_by_key(&key).await.unwrap();
    assert_eq!(kept.unwrap().operation, Some(operation.clone()));
    reopened.links.resume_approved_pushes().await;

    let resumed = reopened.coordination.approval_by_key(&key).await.unwrap();
    let resumed = resumed.unwrap().operation.unwrap();
    assert_ne!(resumed, operation);
    let push = Push::of(&resumed);
    let next = push.step(&reopened, Begun).await.unwrap();
    assert!(matches!(next, ApprovedPushAction::Push { .. }), "{next:?}");
    push.step(&reopened, Pushed).await.unwrap();
    push.worker.exit(0);
    assert_eq!(
        decided(&reopened, &resumed).await.status,
        DecisionStatus::Approved
    );
}
