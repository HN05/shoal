use super::*;
use crate::config::permissions::{Acting, PermissionKey, PermissionsConfig};
use crate::daemon::approvals::{Specification, Target, Undecided};
use crate::daemon::test_support::{given_chat, manager, repository};
use shoal_daemon_base::callers::reach::Question;
use shoal_protocol::approvals::Asking;

/// Space 0, which no lookup of spaces lists, is a space a command asks to
/// reach as any other, as a top-level start or restore needs.
#[tokio::test]
async fn a_command_asks_to_reach_space_zero() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let given = PermissionsConfig {
        control_any_space: Some(Acting::Propose),
        ..PermissionsConfig::default()
    };
    let lead = given_chat(&manager, "lead", "chat", Some(&repo), None, given).await;
    let method = ApprovalMethod::AuthorizeReach {
        action: "shoal start --parent 0".into(),
        asking: vec![Asking {
            question: Question::Control,
            space: SpaceId::root(),
        }],
    };
    let asked = handle(&manager, method, &Caller::of_space(lead.id)).await;
    let Err(error) = asked else {
        panic!("expected an approval request");
    };
    let Ok(Undecided(request)) = error.downcast::<Undecided>() else {
        panic!("expected an approval request");
    };
    assert_eq!(
        request.target,
        Target::Action(PermissionKey::ControlAnySpace)
    );
    let Specification::Action(bound) = &request.specification else {
        panic!("expected an action: {:?}", request.specification);
    };
    assert_eq!(bound.space, Some(SpaceId::root()));
}

/// Only another machine's daemon, which acts as the user, passes on the
/// requests below a space it moved.
#[tokio::test]
async fn a_scoped_caller_never_passes_on_the_requests_below_a_moved_space() {
    let (_temp, manager) = manager().await;
    let mut method = ApprovalMethod::PassOnMoved {
        moved: SpaceId::from("moved"),
    };
    let caller = Caller::of_space(SpaceId::from("lead"));
    let refused = method.scope(&manager, &caller).await.map(drop);
    assert!(refused.is_err(), "{refused:?}");
}
