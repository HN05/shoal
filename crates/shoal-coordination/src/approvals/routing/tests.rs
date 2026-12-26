use std::sync::Arc;

use futures_util::future::BoxFuture;
use shoal_protocol::approvals::action::{ActionDecision, ActionProposal};
use shoal_protocol::config::permissions::{Permissions, PermissionsConfig};

use super::*;
use crate::approvals::Released;
use crate::daemon::Relay;
use crate::stand_in::{Fixture, gate::Ungated, hub::Far};
use shoal_daemon_base::{Absent, permitted_actions::Action};

struct Taking;

impl Relay for Taking {
    fn action_decision_elsewhere(
        &self,
        proposal: ActionProposal,
    ) -> BoxFuture<'_, Result<ActionDecision>> {
        Absent.action_decision_elsewhere(proposal)
    }

    fn message_elsewhere<'a>(
        &'a self,
        _: &'a SpaceId,
        _: crate::notifications::AlertKind,
        _: String,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn ask_machine<'a>(
        &'a self,
        machine: &'a shoal_protocol::hub::Member,
        operation: shoal_protocol::protocol::Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<shoal_protocol::protocol::Body>> {
        Absent.ask_machine(machine, operation, caller)
    }

    fn ask_machine_or_hold<'a>(
        &'a self,
        machine: &'a shoal_protocol::hub::Member,
        operation: shoal_protocol::protocol::Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<shoal_protocol::protocol::Body>> {
        Absent.ask_machine_or_hold(machine, operation, caller)
    }

    fn mark_alerts_elsewhere<'a>(
        &'a self,
        machine: &'a shoal_ids::member_ids::MemberId,
        marks: shoal_protocol::hub::alerts::AlertMarks,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.mark_alerts_elsewhere(machine, marks)
    }

    fn ask_member<'a>(
        &'a self,
        machine: &'a shoal_ids::member_ids::MemberId,
        operation: shoal_protocol::protocol::Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<shoal_protocol::protocol::Body>> {
        Absent.ask_member(machine, operation, caller)
    }
}

async fn decider_of_restart(permissions: PermissionsConfig) -> SpaceId {
    let far = SpaceId::from("far");
    let permissions = Permissions::of_mode(permissions);
    let hub = Far {
        far: far.clone(),
        permissions,
    };
    let fixture = Arc::new(
        Fixture::in_no_hub(|daemon| {
            daemon.gate = Box::new(Ungated);
            daemon.hub = Box::new(hub);
        })
        .await,
    );
    fixture.configure("[permissions]\ndaemon = 'propose'\n");
    let chat = fixture.chat("chat", "chat", None, None).await;
    fixture.run_agent(&chat.id);
    let restart = Action::new(PermissionKey::Daemon, "shoal daemon restart");
    let asked = (fixture.coordination)
        .authorize_action(&**fixture, &Caller::of_space(chat.id.clone()), restart)
        .await;
    let Err(error) = asked else {
        panic!("the chat restarts the daemon without asking");
    };
    let request = error.downcast::<crate::approvals::Undecided>().unwrap().0;
    let parties = vec![far, SpaceId::root()];
    let decider = (fixture.coordination).nearest_holder(&**fixture, &request, parties);
    decider.await.unwrap()
}

#[tokio::test]
async fn a_party_elsewhere_decides_by_the_permissions_its_machine_reports() {
    let decider = decider_of_restart(PermissionsConfig::ROOT).await;
    assert_eq!(decider, SpaceId::from("far"));
    let decider = decider_of_restart(PermissionsConfig::KEY_DEFAULTS).await;
    assert_eq!(decider, SpaceId::root());
}

#[test]
fn the_first_party_that_holds_every_key_at_direct_decides() {
    let (near, far) = (SpaceId::from("near"), SpaceId::from("far"));
    let all = Permissions::of_mode(PermissionsConfig::ROOT);
    let defaults = Permissions::of_mode(PermissionsConfig::KEY_DEFAULTS);
    let parties = |near_holds: Option<Permissions>| {
        vec![
            (near.clone(), near_holds),
            (far.clone(), Some(all)),
            (SpaceId::root(), Some(all)),
        ]
    };
    let keys = [PermissionKey::Merge, PermissionKey::Push];
    assert_eq!(first_holder(parties(Some(all)), &keys), Some(near.clone()));
    assert_eq!(
        first_holder(parties(Some(defaults)), &keys),
        Some(far.clone())
    );
    assert_eq!(first_holder(parties(None), &keys), Some(far.clone()));
    assert_eq!(first_holder(parties(None), &[]), Some(near));
    assert_eq!(first_holder(Vec::new(), &keys), None);
}

#[tokio::test]
async fn a_released_request_passes_on_to_a_party_above_on_another_machine() {
    let far = SpaceId::from("far");
    let hub = Far {
        far: far.clone(),
        permissions: Permissions::of_mode(PermissionsConfig::ROOT),
    };
    let fixture = Arc::new(
        Fixture::in_no_hub(|daemon| {
            daemon.gate = Box::new(Ungated);
            daemon.hub = Box::new(hub);
            daemon.relay = Box::new(Taking);
        })
        .await,
    );
    fixture.configure("[permissions]\ndaemon = 'propose'\n");
    let chat = fixture.chat("chat", "chat", None, None).await;
    fixture.run_agent(&chat.id);
    let restart = Action::new(PermissionKey::Daemon, "shoal daemon restart");
    let asked = (fixture.coordination)
        .authorize_action(&**fixture, &Caller::of_space(chat.id.clone()), restart)
        .await;
    let request = asked
        .unwrap_err()
        .downcast::<crate::approvals::Undecided>()
        .unwrap()
        .0;
    let mut held = *request.clone();
    held.passage.released_above = Some(far.clone());
    let stored = held.clone();
    (fixture.store())
        .write(move |tx| row::write(tx, &stored))
        .await
        .unwrap();
    let released = Released {
        above: far.clone(),
        requests: vec![held],
    };
    (fixture.coordination)
        .pass_on_released(&**fixture, &released)
        .await;
    let passed = fixture.coordination.show_approval(request.number).await;
    assert_eq!(passed.unwrap().decider, Some(far));
}

#[test]
fn a_request_past_a_leaving_decider_keeps_the_parties_above_a_stopped_requester()
-> anyhow::Result<()> {
    use shoal_store::test_support::{migrated, seeds};
    let mut db = migrated()?;
    let [top, leaving, requester] = ["top", "leaving", "requester"].map(SpaceId::from);
    shoal_store::test_support::seeded(&mut db, |tx| {
        for space in [&top, &leaving, &requester] {
            seeds::bare_space(tx, space)?;
        }
        seeds::parent(tx, &leaving, &top)?;
        seeds::parent(tx, &requester, &leaving)
    })?;
    let agents = TrackedAgents::of(&[top.clone(), leaving.clone()]);
    let walk = Walk {
        start: Start::PastLeaving { requester, leaving },
        elsewhere: Vec::new(),
        acted: None,
    };
    let read = shoal_store::test_support::read_with(&db, &[])?;
    assert_eq!(
        walk.parties(&read, &agents)?.parties,
        [top, SpaceId::root()]
    );
    Ok(())
}

fn lock(space: &SpaceId) -> ApprovalRequest {
    ApprovalRequest::new(
        space,
        Target::Resource {
            scope: shoal_protocol::resources::Scope::Global,
            pool: "lock".into(),
        },
        "default",
        Specification::Resource(shoal_protocol::approvals::ResourceSpecification {
            repository: None,
            definition: shoal_protocol::resources::Definition {
                capacity: 1,
                reason: None,
                resources: std::collections::BTreeMap::from([(
                    "lock".to_owned(),
                    shoal_protocol::resources::ResourceConfig::default(),
                )]),
            },
            member: "lock".into(),
            mode: shoal_protocol::resources::LockMode::Write,
        }),
        shoal_protocol::config::repo::Lifetime::Workspace,
        Some("write shared data"),
    )
}

/// A request of `space`, which no permission governs, routed as a new
/// request is.
async fn routed_lock(fixture: &Fixture, space: &SpaceId) -> ApprovalRequest {
    let asked = fixture.coordination.request_approval(lock(space)).await;
    let request = asked.unwrap().unwrap();
    fixture
        .coordination
        .notify_approval(&**fixture, &request)
        .await;
    stored(fixture, &request).await
}

async fn stored(fixture: &Fixture, request: &ApprovalRequest) -> ApprovalRequest {
    let found = fixture.coordination.approval_by_key(&request.key).await;
    found.unwrap().unwrap()
}

#[tokio::test]
async fn a_request_released_before_a_crash_passes_on_once_the_daemon_starts() {
    let fixture = Arc::new(Fixture::in_no_hub(|daemon| daemon.gate = Box::new(Ungated)).await);
    let top = fixture.workspace("top", None).await.id;
    let middle = fixture.workspace("middle", Some(&top)).await.id;
    let child = fixture.workspace("child", Some(&middle)).await.id;
    for space in [&top, &middle, &child] {
        fixture.run_agent(space);
    }
    let request = routed_lock(&fixture, &child).await;
    assert_eq!(request.decider.as_ref(), Some(&middle));
    fixture.stop_agent(&middle);
    let ended = middle.clone();
    (fixture.store())
        .write(move |tx| super::super::release_decided_by(tx, &ended).map(drop))
        .await
        .unwrap();
    let released = stored(&fixture, &request).await;
    assert_eq!(released.decider, None);
    assert_eq!(released.passage.released_above.as_ref(), Some(&top));

    let coordination = &fixture.coordination;
    assert!(coordination.pass_on_left_released(&**fixture).await);
    let passed = stored(&fixture, &request).await;
    assert_eq!(passed.decider.as_ref(), Some(&top));
    assert_eq!(passed.passage.released_above, None);
    assert!(coordination.pass_on_left_released(&**fixture).await);
    assert_eq!(stored(&fixture, &request).await.decider, Some(top));
}

#[tokio::test]
async fn a_released_request_passes_on_to_a_party_here_while_the_hub_cannot_answer() {
    let far = SpaceId::from("far");
    let hub = crate::stand_in::hub::Opening {
        open: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        above: crate::stand_in::hub::Above {
            far: far.clone(),
            below: SpaceId::from("top"),
        },
    };
    let fixture = Arc::new(
        Fixture::in_no_hub(|daemon| {
            daemon.gate = Box::new(Ungated);
            daemon.hub = Box::new(hub);
            daemon.relay = Box::new(Taking);
        })
        .await,
    );
    let top = fixture.workspace("top", None).await.id;
    let middle = fixture.workspace("middle", Some(&top)).await.id;
    let child = fixture.workspace("child", Some(&middle)).await.id;
    for space in [&top, &middle, &child] {
        fixture.run_agent(space);
    }
    let request = routed_lock(&fixture, &child).await;
    fixture.stop_agent(&middle);
    let ended = middle.clone();
    let released = (fixture.store())
        .write(move |tx| super::super::release_decided_by(tx, &ended))
        .await
        .unwrap();

    (fixture.coordination)
        .pass_on_released(&**fixture, &released)
        .await;
    let passed = stored(&fixture, &request).await;
    assert_eq!(passed.decider, Some(top));
    assert_eq!(passed.passage.released_above, None);
}

#[tokio::test]
async fn a_released_request_keeps_its_record_until_the_hub_answers_for_the_parties_above() {
    let open = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (far, top) = (SpaceId::from("far"), SpaceId::from("top"));
    let hub = crate::stand_in::hub::Opening {
        open: open.clone(),
        above: crate::stand_in::hub::Above {
            far: far.clone(),
            below: top.clone(),
        },
    };
    let fixture = Arc::new(
        Fixture::in_no_hub(|daemon| {
            daemon.gate = Box::new(Ungated);
            daemon.hub = Box::new(hub);
            daemon.relay = Box::new(Taking);
        })
        .await,
    );
    let top = fixture.workspace("top", None).await.id;
    let middle = fixture.workspace("middle", Some(&top)).await.id;
    let child = fixture.workspace("child", Some(&middle)).await.id;
    for space in [&middle, &child] {
        fixture.run_agent(space);
    }
    let request = routed_lock(&fixture, &child).await;
    assert_eq!(request.decider.as_ref(), Some(&middle));
    fixture.stop_agent(&middle);
    let ended = middle.clone();
    let released = (fixture.store())
        .write(move |tx| super::super::release_decided_by(tx, &ended))
        .await
        .unwrap();

    let coordination = &fixture.coordination;
    coordination.pass_on_released(&**fixture, &released).await;
    assert!(!coordination.pass_on_left_released(&**fixture).await);
    let kept = stored(&fixture, &request).await;
    assert_eq!(kept.decider, None);
    assert_eq!(kept.passage.released_above, Some(top));

    open.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(coordination.pass_on_left_released(&**fixture).await);
    let passed = stored(&fixture, &request).await;
    assert_eq!(passed.decider, Some(far));
    assert_eq!(passed.passage.released_above, None);
}

#[tokio::test]
async fn a_request_past_a_leaving_decider_never_returns_to_the_party_that_acted_for_it() {
    let fixture = Arc::new(Fixture::in_no_hub(|daemon| daemon.gate = Box::new(Ungated)).await);
    let top = fixture.workspace("top", None).await.id;
    let acting = fixture.workspace("acting", Some(&top)).await.id;
    let child = fixture.workspace("child", Some(&acting)).await.id;
    let own = fixture.workspace("own", Some(&acting)).await.id;
    for space in [&top, &acting, &own] {
        fixture.run_agent(space);
    }
    let made_by_acting = routed_lock(&fixture, &child).await;
    assert_eq!(made_by_acting.decider.as_ref(), Some(&top));
    assert_eq!(made_by_acting.passage.acting.as_ref(), Some(&acting));
    let made_by_own = routed_lock(&fixture, &own).await;
    let from = Caller::of_space(acting.clone());
    let selector = SpaceSelector::id(&acting);
    let escalated = (fixture.coordination)
        .escalate_approval(&**fixture, &from, &selector, made_by_own.number, None)
        .await
        .unwrap();
    assert_eq!(escalated.decider.as_ref(), Some(&top));
    fixture.stop_agent(&own);

    let coordination = &fixture.coordination;
    coordination.pass_on_from(&**fixture, &[top]).await.unwrap();
    assert_eq!(stored(&fixture, &made_by_acting).await.decider, None);
    assert_eq!(stored(&fixture, &made_by_own).await.decider, Some(acting));
}

#[tokio::test]
async fn a_request_past_a_removed_decider_elsewhere_passes_on_to_a_party_above_it() {
    let (far, gone) = (SpaceId::from("far"), SpaceId::from("gone"));
    let child = SpaceId::from("child");
    let hub = crate::stand_in::hub::Above {
        far: far.clone(),
        below: child.clone(),
    };
    let fixture = Arc::new(
        Fixture::in_no_hub(|daemon| {
            daemon.gate = Box::new(Ungated);
            daemon.hub = Box::new(hub);
            daemon.relay = Box::new(Taking);
        })
        .await,
    );
    let child = fixture.workspace("child", None).await.id;
    fixture.run_agent(&child);
    let request = routed_lock(&fixture, &child).await;
    assert_eq!(request.decider.as_ref(), Some(&far));
    let mut routed = request.clone();
    routed.decider = Some(gone);
    let written = routed.clone();
    (fixture.store())
        .write(move |tx| row::write(tx, &written))
        .await
        .unwrap();

    let coordination = &fixture.coordination;
    (coordination.pass_past_removed_decider(&**fixture, &routed))
        .await
        .unwrap();
    assert_eq!(stored(&fixture, &request).await.decider, Some(far));
}

#[tokio::test]
async fn a_port_s_approval_completes_while_a_simulator_boots() {
    let fixture = Arc::new(Fixture::in_no_hub(|daemon| daemon.gate = Box::new(Ungated)).await);
    let space = fixture.workspace("ports", None).await.id;
    let port = ApprovalRequest::new(
        &space,
        Target::Port("web".into()),
        "default",
        Specification::Port(shoal_protocol::approvals::PortSpecification {
            env: "PORT".into(),
            on_conflict: shoal_protocol::config::repo::ConflictPolicy::Suggest,
            preferred: None,
            range: [3000, 3999],
        }),
        shoal_protocol::config::repo::Lifetime::Workspace,
        Some("serve the web app"),
    );
    let asked = fixture.coordination.request_approval(port).await;
    let request = asked.unwrap().unwrap();
    let _booting = fixture.coordination.gates.lock_simulators().await;

    let decided = (fixture.coordination).decide_approval(
        &**fixture,
        request.number,
        true,
        None,
        Default::default(),
        None,
    );
    let decided = shoal_core::test_support::stalls::guard("the port's approval", decided).await;
    assert_eq!(decided.unwrap().status, DecisionStatus::Approved);
}
