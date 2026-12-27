use anyhow::{Result, bail};
use shoal_daemon_base::alerts::{Kept, Refused, of_recipient, unread_of};
use shoal_daemon_base::notifications::Recorded as Queued;
use shoal_daemon_base::signals::Wake;
use shoal_protocol::config::permissions::PermissionKey;
use shoal_store::{State, test_support};

use super::super::routing::{decide, route};
use super::super::store::{record_withdrawal, withdraw};
use super::super::tests::{owners, pending_port, sample};
use super::super::{Target, check};
use super::*;
use crate::daemon::{AlertRecords, NoticeRecords, ReviewRecords, SpaceRecords, TurnRecords};
use crate::stand_in::{Fixture, bare::Bare, gate::Ungated, outbox::Outbox};

fn store() -> Result<rusqlite::Connection> {
    test_support::migrated_with(crate::migrations::TESTED)
}

fn space(name: &str) -> SpaceId {
    SpaceId::from(name)
}

fn stored(tx: &Write<'_>, request: &ApprovalRequest) -> ApprovalRequest {
    by_key(&tx.read(), &request.key).unwrap().unwrap()
}

fn users_notices_of(state: &State, request: &ApprovalRequest) -> usize {
    let about = |kept: &Kept| kept.subject() == Some(request.key.as_str());
    unread_of(state, None)
        .iter()
        .filter(|kept| about(kept))
        .count()
}

fn user_alerted() -> FollowUps {
    Alerted {
        user: true,
        ..Alerted::default()
    }
    .into()
}

/// Records whose spaces here refuse every alert.
struct Refusing(Bare);

impl AlertRecords for Refusing {
    fn queue_alert_in(
        &self,
        _: &Write<'_>,
        _: &SpaceId,
        _: &NewAlert,
        _: bool,
    ) -> Result<Result<Queued, Refused>> {
        Ok(Err(Refused::Full))
    }
}

impl Records for Refusing {
    fn notices(&self) -> &dyn NoticeRecords {
        self.0.notices()
    }

    fn spaces(&self) -> &dyn SpaceRecords {
        self.0.spaces()
    }

    fn reviews(&self) -> &dyn ReviewRecords {
        self.0.reviews()
    }

    fn turns(&self) -> &dyn TurnRecords {
        self.0.turns()
    }

    fn alerts(&self) -> &dyn AlertRecords {
        self
    }
}

#[tokio::test]
async fn routing_queues_the_deciders_alert_without_running_follow_ups() {
    let fixture = Fixture::new().await;
    let (owner, decider) = (fixture.workspace("owner", None).await, space("decider"));
    fixture.workspace("decider", None).await;
    let records = fixture.daemon.clone();
    let routed = decider.clone();
    let (request, follow_ups) = (fixture.store())
        .write(move |tx| {
            let request = sample_for(&owner.id);
            let request = check(tx, request)?.expect("a new request waits");
            route(tx, &*records, &request.key, &routed, None, None)
        })
        .await
        .unwrap();
    assert_eq!(follow_ups, FollowUps::wake(Wake::Messages));
    drop(follow_ups);
    let queued = fixture.queued(&decider).await;
    assert!(
        queued == [request.routed_message()],
        "the decider's alerts: {queued:?}"
    );
}

#[tokio::test]
async fn a_late_store_error_rolls_the_routing_back_with_its_notice() {
    let fixture = Fixture::new().await;
    let owner = fixture.workspace("owner", None).await;
    fixture.workspace("decider", None).await;
    let records = fixture.daemon.clone();
    let failed: Result<FollowUps> = (fixture.store())
        .write(move |tx| {
            let request = check(tx, sample_for(&owner.id))?.expect("a new request waits");
            let (_, follow_ups) =
                route(tx, &*records, &request.key, &space("decider"), None, None)?;
            drop(follow_ups);
            bail!("the write failed after routing")
        })
        .await;
    assert!(failed.is_err());
    assert_eq!(
        fixture.queued(&space("decider")).await,
        Vec::<String>::new()
    );
    let requests = fixture
        .coordination
        .approval_requests(&*fixture.daemon, None);
    assert!(requests.await.unwrap().is_empty());
}

fn sample_for(owner: &SpaceId) -> ApprovalRequest {
    sample(owner, Target::Port("web".into()))
}

#[test]
fn a_decider_elsewhere_has_the_hub_carry_its_announcement_with_a_hand_back() -> Result<()> {
    let mut db = store()?;
    let tx = test_support::write(&mut db)?;
    owners(&tx)?;
    let records = Bare::default();
    let request = pending_port(&tx, "web")?;
    let (routed, follow_ups) = route(&tx, &records, &request.key, &space("far"), None, None)?;
    assert_eq!(routed.decider, Some(space("far")));
    assert_eq!(follow_ups, FollowUps::wake(Wake::HubOutbox));
    let events = records.outbox.events();
    let [(told, fallback)] = events.as_slice() else {
        panic!("the outbox holds {events:?}");
    };
    assert_eq!(told.above, space("far"));
    let hand_back = HandBack {
        approval: request.key.clone(),
        decider: space("far"),
    };
    assert_eq!(fallback, &Fallback::HandBack(Box::new(hand_back)));
    Ok(())
}

#[test]
fn repeated_announcement_to_space_0_keeps_one_user_notice() -> Result<()> {
    let mut db = store()?;
    let tx = test_support::write(&mut db)?;
    owners(&tx)?;
    let request = pending_port(&tx, "web")?;
    let (routed, follow_ups) = route(
        &tx,
        &Bare::default(),
        &request.key,
        &SpaceId::root(),
        None,
        None,
    )?;
    assert_eq!((routed.decider, follow_ups), (None, user_alerted()));
    let again = announce_again(&tx, &Bare::default(), &stored(&tx, &request))?;
    assert_eq!(again, FollowUps::default());
    assert_eq!(users_notices_of(&tx.state(), &request), 1);
    Ok(())
}

#[test]
fn a_decided_request_is_not_announced_again() -> Result<()> {
    let mut db = store()?;
    let tx = test_support::write(&mut db)?;
    owners(&tx)?;
    let request = pending_port(&tx, "web")?;
    let _ = route(
        &tx,
        &Bare::default(),
        &request.key,
        &space("other"),
        None,
        None,
    )?;
    let routed = stored(&tx, &request);
    decide(&tx, &Bare::default(), &request.key, false)?;
    let again = announce_again(&tx, &Bare::default(), &routed)?;
    assert_eq!(again, FollowUps::default());
    assert_eq!(unread_of(&tx.state(), Some(&space("other"))).len(), 1);
    Ok(())
}

#[test]
fn a_decider_that_refuses_gives_the_request_to_the_user_in_the_same_write() -> Result<()> {
    let mut db = store()?;
    let tx = test_support::write(&mut db)?;
    owners(&tx)?;
    let request = pending_port(&tx, "web")?;
    let refusing = Refusing(Bare::default());
    let (routed, follow_ups) = route(&tx, &refusing, &request.key, &space("other"), None, None)?;
    assert_eq!((&routed.decider, follow_ups), (&None, user_alerted()));
    assert_eq!(stored(&tx, &request).decider, None);
    assert_eq!(users_notices_of(&tx.state(), &request), 1);
    Ok(())
}

#[test]
fn a_decider_elsewhere_without_a_network_gives_the_request_to_the_user() -> Result<()> {
    let mut db = store()?;
    let tx = test_support::write(&mut db)?;
    owners(&tx)?;
    let request = pending_port(&tx, "web")?;
    let alone = Bare {
        outbox: Outbox {
            alone: true,
            ..Outbox::default()
        },
    };
    let (routed, _) = route(&tx, &alone, &request.key, &space("far"), None, None)?;
    assert_eq!(routed.decider, None);
    assert_eq!(users_notices_of(&tx.state(), &request), 1);
    Ok(())
}

#[test]
fn a_decision_tells_its_requester_unless_its_command_awaits_it() -> Result<()> {
    let mut db = store()?;
    let tx = test_support::write(&mut db)?;
    owners(&tx)?;
    let request = pending_port(&tx, "web")?;
    let decided = decide(&tx, &Bare::default(), &request.key, true)?;
    assert_eq!(decided.follow_ups, FollowUps::wake(Wake::Messages));
    let state = tx.state();
    let told = unread_of(&state, Some(&request.space_id));
    let [told] = told.as_slice() else {
        panic!("the requester's alerts: {told:?}");
    };
    assert_eq!(told.message(), decided.request.decision_message());
    let repeated = decide(&tx, &Bare::default(), &request.key, true)?;
    assert_eq!(repeated.follow_ups, FollowUps::default());
    let awaited = ApprovalRequest {
        target: Target::Action(PermissionKey::AgentToolCalls),
        ..decided.request
    };
    let silent = tell_requester(&tx, &Bare::default(), &awaited)?;
    assert_eq!(silent, FollowUps::default());
    assert_eq!(unread_of(&tx.state(), Some(&request.space_id)).len(), 1);
    Ok(())
}

#[test]
fn a_withdrawal_retracts_the_user_s_unread_notice_and_tells_no_one_else() -> Result<()> {
    let mut db = store()?;
    let tx = test_support::write(&mut db)?;
    owners(&tx)?;
    let request = pending_port(&tx, "web")?;
    let _ = route(
        &tx,
        &Bare::default(),
        &request.key,
        &SpaceId::root(),
        None,
        None,
    )?;
    let (_, follow_ups) = record_withdrawal(&tx, &Bare::default(), &request)?;
    assert_eq!(follow_ups, FollowUps::default());
    assert!(unread_of(&tx.state(), None).is_empty());
    Ok(())
}

#[test]
fn a_withdrawal_tells_the_decider_here_elsewhere_or_else_the_user() -> Result<()> {
    let mut db = store()?;
    let tx = test_support::write(&mut db)?;
    owners(&tx)?;
    let records = Bare::default();
    let here = pending_port(&tx, "here")?;
    let _ = route(&tx, &records, &here.key, &space("other"), None, None)?;
    let (withdrawn, _) = record_withdrawal(&tx, &records, &here)?;
    let state = tx.state();
    let decider_has = unread_of(&state, Some(&space("other")));
    let told = format!("worker: {}", withdrawn.withdrawal_notification());
    assert!(
        decider_has.iter().any(|kept| kept.message() == told),
        "the decider's alerts: {decider_has:?}"
    );
    let far = pending_port(&tx, "far")?;
    let _ = route(&tx, &records, &far.key, &space("far"), None, None)?;
    let _ = record_withdrawal(&tx, &records, &far)?;
    let events = records.outbox.events();
    assert_eq!(
        events.last().map(|(_, fallback)| fallback),
        Some(&Fallback::User)
    );
    let refusing = Refusing(Bare::default());
    let refused = pending_port(&tx, "refused")?;
    let mut held = stored(&tx, &refused);
    held.decider = Some(space("other"));
    row::write(&tx, &held)?;
    let (withdrawn, follow_ups) = record_withdrawal(&tx, &refusing, &refused)?;
    assert_eq!(follow_ups, user_alerted());
    let state = tx.state();
    let users = unread_of(&state, None);
    let message = withdrawn.withdrawal_notification();
    assert!(
        users.iter().any(|kept| kept.message() == message),
        "the user's alerts: {users:?}"
    );
    Ok(())
}

/// Record `request` as routed to `decider`, as a routing would.
fn held_by(tx: &Write<'_>, request: &ApprovalRequest, decider: &SpaceId) -> Result<()> {
    let held = ApprovalRequest {
        decider: Some(decider.clone()),
        routed: true,
        ..stored(tx, request)
    };
    row::write(tx, &held)
}

#[test]
fn a_refusal_from_elsewhere_gives_back_only_a_request_still_waiting_there() -> Result<()> {
    let mut db = store()?;
    let tx = test_support::write(&mut db)?;
    owners(&tx)?;
    let far = space("far");
    let waiting = pending_port(&tx, "waiting")?;
    held_by(&tx, &waiting, &far)?;
    assert_eq!(hand_back(&tx, &waiting.key, Some(&far))?, user_alerted());
    assert_eq!(stored(&tx, &waiting).decider, None);
    assert_eq!(users_notices_of(&tx.state(), &waiting), 1);
    let withdrawn = pending_port(&tx, "withdrawn")?;
    held_by(&tx, &withdrawn, &far)?;
    withdraw(&tx, &withdrawn)?;
    let unchanged = hand_back(&tx, &withdrawn.key, Some(&far))?;
    assert_eq!(unchanged, FollowUps::default());
    assert_eq!(stored(&tx, &withdrawn).status, DecisionStatus::Withdrawn);
    let passed = pending_port(&tx, "passed")?;
    held_by(&tx, &passed, &space("other"))?;
    let unchanged = hand_back(&tx, &passed.key, Some(&far))?;
    assert_eq!(unchanged, FollowUps::default());
    assert_eq!(stored(&tx, &passed).decider, Some(space("other")));
    let notified = [&withdrawn, &passed].map(|request| users_notices_of(&tx.state(), request));
    assert_eq!(notified, [0, 0]);
    Ok(())
}

#[tokio::test]
async fn a_chat_decides_the_request_it_was_announced_and_its_requester_hears() {
    let fixture = Fixture::in_no_hub(|daemon| daemon.gate = Box::new(Ungated)).await;
    let chat = fixture.chat("lead", "chat", None, None).await;
    let child = fixture.workspace("child", Some(&chat.id)).await;
    fixture.run_agent(&chat.id);
    fixture.run_agent(&child.id);
    let asked = sample_for(&child.id);
    let request = (fixture.store())
        .write(move |tx| Ok(check(tx, asked)?.expect("a new request waits")))
        .await
        .unwrap();
    (fixture.coordination)
        .notify_approval(&*fixture.daemon, &request)
        .await;
    let routed = fixture
        .coordination
        .show_approval(request.number)
        .await
        .unwrap();
    assert_eq!(routed.decider, Some(chat.id.clone()));
    assert_eq!(fixture.queued(&chat.id).await, [routed.routed_message()]);
    let lead = crate::scope::Caller::of_space(chat.id.clone());
    let decided = (fixture.coordination)
        .decide_routed_approval(
            &*fixture.daemon,
            &lead,
            request.number,
            false,
            None,
            Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        fixture.queued(&child.id).await,
        [decided.decision_message()]
    );
    let state = fixture.store().state();
    assert!(of_recipient(&state, None).is_empty());
}
