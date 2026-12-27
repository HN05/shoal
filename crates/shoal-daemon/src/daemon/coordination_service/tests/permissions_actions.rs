//! Taking an action a permission governs: at once, after approval, or not
//! at all.
use crate::daemon::scope::Access;
use crate::{
    config::permissions::PermissionKey,
    daemon::{
        approvals::{Target, Undecided},
        scope::Caller,
        test_support::{chat, manager, repository},
    },
};

fn caller(space: &shoal_ids::space_ids::SpaceId) -> Caller {
    Caller {
        space_id: space.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    }
}

/// The request `result` waits for or was refused by.
fn undecided(result: anyhow::Result<()>) -> Box<crate::daemon::approvals::ApprovalRequest> {
    let error = result.unwrap_err();
    match error.downcast::<Undecided>() {
        Ok(Undecided(request)) => request,
        Err(error) => panic!("expected an approval request: {error:#}"),
    }
}

#[tokio::test]
async fn administering_shoal_follows_the_admin_permission() {
    use crate::{daemon::scope::Scoped, protocol::RecoveryMethod};

    let (_temp, manager) = manager().await;
    let master = chat(&manager, "master", "orchestrate", None, None).await;
    let worker = chat(&manager, "worker", "chat", None, Some(&master.id)).await;
    let repair = || RecoveryMethod::Reconcile {
        workspace: None,
        options: Default::default(),
    };
    // A master session administers at once; the chat below it asks it.
    (repair().scope(&manager, &caller(&master.id)))
        .await
        .unwrap();
    let mut asking = repair();
    let request = undecided(asking.scope(&manager, &caller(&worker.id)).await.map(drop));
    assert_eq!(request.target, Target::Action(PermissionKey::Admin));
    let routed = manager
        .coordination
        .show_approval(request.number)
        .await
        .unwrap();
    assert_eq!(routed.decider.as_ref(), Some(&master.id));
}

#[tokio::test]
async fn reading_the_user_s_notifications_follows_the_notifications_permission() {
    use crate::{daemon::scope::Scoped, protocol::AlertMethod};

    let (_temp, manager) = manager().await;
    let master = chat(&manager, "master", "orchestrate", None, None).await;
    let below = chat(&manager, "below", "chat", None, Some(&master.id)).await;
    let list = || AlertMethod::ListAlerts {
        recorded_on: None,
        to: crate::protocol::AlertsFor::User,
        unread_only: false,
        limit: 10,
    };
    (list().scope(&manager, &caller(&master.id))).await.unwrap();
    // Nothing asks approval for them: a denied space is refused.
    let error = (list().scope(&manager, &caller(&below.id)))
        .await
        .unwrap_err();
    assert!(error.downcast_ref::<Undecided>().is_none(), "{error:#}");
}

#[tokio::test]
async fn a_chat_without_a_repository_decides_a_remote_action_in_the_local_checkout() {
    use shoal_ids::repository_ids::RepositoryId;
    use shoal_protocol::{
        approvals::{
            ActionSpecification, Specification,
            action::{ActionDecision, ActionProposal, ApprovalUse},
        },
        hub::link::{Call, Reply},
    };

    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let url = "https://example.org/team/app.git";
    crate::test_support::git(&checkout, &["remote", "add", "origin", url]);
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let master = chat(&manager, "master", "orchestrate", None, None).await;
    let below = chat(&manager, "below", "chat", None, Some(&master.id)).await;
    let ask = |usage| {
        let proposal = ActionProposal {
            requester: below.id.clone(),
            key: PermissionKey::SkipQueue,
            usage,
            specification: ActionSpecification {
                action: "start the agent now".into(),
                repository: Some(RepositoryId::from("remote".to_owned())),
                space: None,
                worktree: None,
                detail: None,
            },
        };
        let call = Call::ActionApproval {
            proposal,
            origin: Some(shoal_protocol::repository::OriginKey::of(url)),
        };
        shoal_hub::test_support::answer_hub_call(&manager.hub, &*manager, call)
    };
    let reply = ask(ApprovalUse::Check).await;
    let Reply::ActionDecision(ActionDecision::Withheld(request)) = reply else {
        panic!("{reply:?}");
    };
    let routed = manager
        .coordination
        .show_approval(request.number)
        .await
        .unwrap();
    assert_eq!(routed.decider.as_ref(), Some(&master.id));
    let Specification::Action(action) = routed.specification else {
        panic!("{routed:?}");
    };
    assert_eq!(action.repository, Some(repo.id));
    manager
        .coordination
        .decide_routed_approval(
            &*manager,
            &caller(&master.id),
            request.number,
            true,
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let retry = ask(ApprovalUse::Take).await;
    assert!(
        matches!(retry, Reply::ActionDecision(ActionDecision::Approved)),
        "{retry:?}"
    );
}
