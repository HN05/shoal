use std::sync::Arc;

use futures_util::future::BoxFuture;
use shoal_protocol::approvals::action::{ActionDecision, ActionProposal};
use shoal_protocol::config::permissions::{Permissions, PermissionsConfig};

use super::*;
use crate::approvals::Released;
use crate::daemon::Relay;
use crate::stand_in::{Fixture, gate::Ungated, hub::Far};
use shoal_daemon_base::{Absent, permitted_actions::Action};

/// The other machines, which take each message sent to them.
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

    fn pass_up<'a>(
        &'a self,
        above: SpaceId,
        event: crate::daemon::PassedUp<'a>,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.pass_up(above, event)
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

/// The party of `far` and space 0 that decides a request to restart the
/// daemon from a chat, where `far`'s machine reports `permissions`.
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
    // Defaults propose merges, and a machine that reports nothing holds
    // nothing.
    assert_eq!(
        first_holder(parties(Some(defaults)), &keys),
        Some(far.clone())
    );
    assert_eq!(first_holder(parties(None), &keys), Some(far.clone()));
    // A request no key governs goes to the nearest party.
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
    // Released by a decider whose parent runs on the other machine, as
    // its release recorded it.
    let released = Released {
        above: far.clone(),
        requests: vec![*request.clone()],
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
    // The requester's agent stopped since it made the request.
    let agents = TrackedAgents::of(&[top.clone(), leaving.clone()]);
    let walk = Walk {
        start: Start::PastLeaving { requester, leaving },
        elsewhere: Vec::new(),
    };
    let read = shoal_store::test_support::read_with(&db, &[])?;
    assert_eq!(walk.parties(&read, &agents)?, [top, SpaceId::root()]);
    Ok(())
}
