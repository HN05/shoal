use super::delivery::{Recipient, refusal};
use rusqlite::Connection;
use serde_json::json;
use shoal_core::test_support::stalls::guard;
use shoal_daemon_base::claims::ClaimKind;
use shoal_protocol::hub::link::Reply;
use shoal_protocol::hub::routing::{Forwarded, Vouched};

use super::*;

fn database() -> Connection {
    crate::test_support::with_machines(&["desk", "laptop"])
}

/// A message for the user, which names no space.
fn held(summary: &str) -> Held {
    let told = json!({
        "above": SpaceId::ROOT, "for_user": false, "delivery": summary,
        "record": {"alert": {"kind": "approval_decided", "message": summary, "wakes": true}},
    });
    Held {
        sender: MemberId::from("desk".to_owned()),
        sender_space: Some(SpaceId::from("child".to_owned())),
        call: Call::Tell {
            told: serde_json::from_value(told).unwrap(),
        },
        summary: summary.into(),
    }
}

fn message(call: &Call) -> String {
    match call {
        Call::Tell { told } => told.record.texts().1,
        call => panic!("held {call:?}"),
    }
}

#[test]
fn a_machine_gets_what_the_hub_held_for_it_oldest_first() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let laptop = MemberId::from("laptop".to_owned());
    let (now, expires) = (UnixTime::now(), UnixTime::now() + LIFETIME);
    push(&tx, &laptop, &held("first"), now, expires).unwrap();
    push(&tx, &laptop, &held("second"), now, expires).unwrap();
    let desk = MemberId::from("desk".to_owned());
    assert!(
        claim_first(&tx, &desk, now, &HashSet::new())
            .unwrap()
            .is_none()
    );
    let (seq, call) = claim_first(&tx, &laptop, now, &HashSet::new())
        .unwrap()
        .unwrap();
    assert_eq!(message(&call.held.call), "first");
    assert_eq!(call.held.sender, desk);
    let (_, call) = claim_first(&tx, &laptop, now, &HashSet::new())
        .unwrap()
        .unwrap();
    assert_eq!(message(&call.held.call), "second");
    remove(&tx, seq);
}

#[test]
fn a_claim_that_never_left_goes_again_and_one_left_by_a_stop_never_does() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let laptop = MemberId::from("laptop".to_owned());
    let (now, expires) = (UnixTime::now(), UnixTime::now() + LIFETIME);
    push(&tx, &laptop, &held("unsent"), now, expires).unwrap();
    push(&tx, &laptop, &held("uncertain"), now, expires).unwrap();
    let (unsent, _) = claim_first(&tx, &laptop, now, &HashSet::new())
        .unwrap()
        .unwrap();
    release(&tx, unsent).unwrap();
    let (_, again) = claim_first(&tx, &laptop, now, &HashSet::new())
        .unwrap()
        .unwrap();
    assert_eq!(message(&again.held.call), "unsent");
    claim_first(&tx, &laptop, now, &HashSet::new())
        .unwrap()
        .unwrap();
    let left: Vec<String> = (take_claimed(&tx, &laptop).unwrap().uncertain.iter())
        .map(|lapsed| message(&lapsed.held.call))
        .collect();
    assert_eq!(left, ["unsent", "uncertain"]);
    assert!(
        claim_first(&tx, &laptop, now, &HashSet::new())
            .unwrap()
            .is_none()
    );
}

#[test]
fn the_hub_drops_only_what_expired_with_whom_it_was_for() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let laptop = MemberId::from("laptop".to_owned());
    let now = UnixTime::now();
    let lapsed_at = now - Duration::from_secs(60);
    push(&tx, &laptop, &held("old"), lapsed_at - LIFETIME, lapsed_at).unwrap();
    push(&tx, &laptop, &held("new"), now, now + LIFETIME).unwrap();
    let (_, call) = claim_first(&tx, &laptop, now, &HashSet::new())
        .unwrap()
        .unwrap();
    assert_eq!(message(&call.held.call), "new");
    release(&tx, 2).unwrap();
    let lapsed = take_expired(&tx, now).unwrap();
    assert_eq!(lapsed.len(), 1);
    assert_eq!(lapsed[0].waited_for, WaitedFor::Machine(laptop.clone()));
    assert_eq!(lapsed[0].held.summary, "old");
    assert_eq!(lapsed[0].held.sender_space, held("old").sender_space);
    let (_, call) = claim_first(&tx, &laptop, now, &HashSet::new())
        .unwrap()
        .unwrap();
    assert_eq!(message(&call.held.call), "new");
    forget(&tx, &laptop).unwrap();
    assert!(
        claim_first(&tx, &laptop, now, &HashSet::new())
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_held_request_the_machine_answered_with_an_error_was_refused() {
    use shoal_protocol::protocol::{Body, ErrorCode, Response};
    let answered = |body: Body| {
        let frames = vec![serde_json::to_value(Response::new(1, body)).unwrap()];
        Reply::Answered(shoal_protocol::hub::routing::Answered { frames })
    };
    let refused = answered(Body::error(ErrorCode::UnprovenStop, "it may still run"));
    assert_eq!(refusal(&refused).as_deref(), Some("it may still run"));
    assert_eq!(refusal(&answered(Body::Ok)), None);
}

#[test]
fn the_sender_hears_of_each_member_that_a_held_alert_did_not_reach() {
    use shoal_protocol::alerts::{
        MissingSpace, Reached, ReachedSpace, Recipient, RefusedSpace, Sent,
    };
    use shoal_protocol::protocol::{Body, Response};
    let answered = |reached: Reached| {
        let sent = Sent {
            alerts: vec![70],
            reached,
            ..Sent::default()
        };
        let frames = vec![serde_json::to_value(Response::new(1, Body::Sent(sent))).unwrap()];
        Reply::Answered(shoal_protocol::hub::routing::Answered { frames })
    };
    let recipient = |id: &str, number: u32| Recipient {
        number: number.into(),
        id: SpaceId::from(id),
        name: id.into(),
    };
    let taken = Reached {
        now: vec![ReachedSpace {
            space: recipient("docs", 4),
            worktree: true,
            wakes: false,
        }],
        ..Reached::default()
    };
    assert_eq!(refusal(&answered(taken.clone())), None);
    let partly = Reached {
        refused: vec![RefusedSpace {
            space: recipient("full", 5),
            worktree: true,
            error: "it has too many".into(),
        }],
        missing: vec![MissingSpace {
            space: shoal_protocol::space_names::SpaceSelector::Number(6.into()),
            error: "it was removed".into(),
        }],
        ..taken
    };
    let reason = refusal(&answered(partly)).unwrap();
    for part in ["a70", "s5", "it has too many", "s6", "it was removed"] {
        assert!(reason.contains(part), "{reason}");
    }
    assert!(!reason.contains("s4"), "{reason}");
}

fn request(summary: &str, space: Option<&str>) -> Held {
    let request = Forwarded {
        caller: Vouched::User,
        method: json!({"send": {}}),
        summary: summary.into(),
        space: space.map(|space| SpaceId::from(space.to_owned())),
        unheard: false,
    };
    Held {
        call: Call::Serve { request },
        ..held(summary)
    }
}

fn for_space(summary: &str, space: &str) -> Held {
    let mut held = held(summary);
    if let Call::Tell { told } = &mut held.call {
        told.above = SpaceId::from(space);
    }
    held
}

fn list(tx: &Write<'_>, machine: &str, space: &str) {
    crate::test_support::record_listed_space(tx, machine, (space, 1), &json!({})).unwrap();
}

fn claimed(tx: &Write<'_>, member: &MemberId, now: UnixTime) -> Vec<String> {
    let mut summaries = Vec::new();
    while let Some((seq, call)) = claim_first(tx, member, now, &HashSet::new()).unwrap() {
        summaries.push(call.held.summary);
        remove(tx, seq);
    }
    summaries
}

#[test]
fn what_the_hub_holds_for_a_space_goes_to_the_machine_that_has_the_space_then() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let (laptop, desk) = (MemberId::from("laptop"), MemberId::from("desk"));
    let plan = SpaceId::from("plan");
    list(&tx, "laptop", "plan");
    pool(&tx, &laptop, "pooled");
    let (now, expires) = (UnixTime::now(), UnixTime::now() + LIFETIME);
    let held = [
        for_space("event", "plan"),
        for_space("pooled event", "pooled"),
        for_space("ended event", "ended"),
        request("request", Some("plan")),
        request("machine request", None),
        held("user's message"),
    ];
    for held in &held {
        push(&tx, &laptop, held, now, expires).unwrap();
    }
    crate::directory::claim_space(&tx, &desk, &plan).unwrap();
    assert_eq!(claimed(&tx, &desk, now), ["event", "request"]);
    assert_eq!(
        claimed(&tx, &laptop, now),
        ["ended event", "machine request", "user's message"],
        "a space that ended leaves its calls with the machine they were sent to",
    );
    let left: Vec<String> = (tx.state().all::<HeldKind>())
        .map(|held| held.summary.clone())
        .collect();
    assert_eq!(left, ["pooled event"], "a space in the pool waits");
}

/// `machine` lists `space` and gave it up to the pool.
fn pool(tx: &Write<'_>, machine: &MemberId, space: &str) {
    use crate::packages::handovers::{decide::Event, records::change};
    list(tx, machine.as_str(), space);
    let taken_over = Event::TakenOver { connected: false };
    let _ = change(tx, (machine, &SpaceId::from(space)), taken_over).unwrap();
}

#[test]
fn a_call_claimed_for_one_machine_stays_with_it_until_released() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let (laptop, desk) = (MemberId::from("laptop"), MemberId::from("desk"));
    let plan = SpaceId::from("plan");
    list(&tx, "laptop", "plan");
    let now = UnixTime::now();
    push(
        &tx,
        &laptop,
        &for_space("event", "plan"),
        now,
        now + LIFETIME,
    )
    .unwrap();
    let (seq, _) = claim_first(&tx, &laptop, now, &HashSet::new())
        .unwrap()
        .unwrap();
    crate::directory::claim_space(&tx, &desk, &plan).unwrap();
    assert!(take_claimed(&tx, &desk).unwrap().uncertain.is_empty());
    assert!(claimed(&tx, &desk, now).is_empty());
    assert_eq!(release(&tx, seq).unwrap(), Some(desk.clone()), "wakes desk");
    assert_eq!(claimed(&tx, &desk, now), ["event"]);
}

#[test]
fn a_held_call_that_lapsed_names_the_machine_its_space_waited_on() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let laptop = MemberId::from("laptop");
    list(&tx, "laptop", "plan");
    pool(&tx, &laptop, "pooled");
    let now = UnixTime::now();
    let lapsed_at = now - Duration::from_secs(60);
    for space in ["plan", "pooled"] {
        let held = for_space(space, space);
        push(&tx, &laptop, &held, lapsed_at - LIFETIME, lapsed_at).unwrap();
    }
    let lapsed: Vec<WaitedFor> = (take_expired(&tx, now).unwrap().into_iter())
        .map(|lapsed| lapsed.waited_for)
        .collect();
    assert_eq!(
        lapsed,
        [
            WaitedFor::Machine(laptop),
            WaitedFor::Space(SpaceId::from("pooled"))
        ]
    );
}

#[test]
fn forgetting_a_machine_keeps_what_the_hub_holds_for_its_spaces() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let laptop = MemberId::from("laptop");
    let now = UnixTime::now();
    push(&tx, &laptop, &held("machine"), now, now + LIFETIME).unwrap();
    push(
        &tx,
        &laptop,
        &for_space("space", "plan"),
        now,
        now + LIFETIME,
    )
    .unwrap();
    forget(&tx, &laptop).unwrap();
    let left: Vec<String> = (tx.state().all::<HeldKind>())
        .map(|held| held.summary.clone())
        .collect();
    assert_eq!(left, ["space"]);
}

#[test]
fn the_sender_of_a_request_it_does_not_hear_of_is_told_nothing() {
    let heard = request("heard", None);
    let mut unheard = request("unheard", None);
    if let Call::Serve { request } = &mut unheard.call {
        request.unheard = true;
    }
    assert!(reported(&heard.call));
    assert!(!reported(&unheard.call));
}

#[test]
fn a_call_another_release_held_is_dropped_and_the_next_one_claimed() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let laptop = MemberId::from("laptop".to_owned());
    let (now, expires) = (UnixTime::now(), UnixTime::now() + LIFETIME);
    push(&tx, &laptop, &held("stale"), now, expires).unwrap();
    push(&tx, &laptop, &held("current"), now, expires).unwrap();
    let stale = crate::kept_messages::kept_by(Some("0.0.1"), &held("stale").call);
    let first = tx.state().all::<HeldKind>().next().unwrap().clone();
    tx.put(
        &HeldWriter::new(),
        StoredHeld {
            call: stale,
            ..first
        },
    );

    let (_, call) = claim_first(&tx, &laptop, now, &HashSet::new())
        .unwrap()
        .unwrap();
    assert_eq!(message(&call.held.call), "current");
    let left: Vec<String> = (tx.state().all::<HeldKind>())
        .map(|held| held.summary.clone())
        .collect();
    assert_eq!(left, ["current"]);
}

async fn sent(hub: &Hub, member: &MemberId) -> Vec<bool> {
    (held_by(&hub.store.state(), member).unwrap().iter())
        .map(|held| held.to.delivering())
        .collect()
}

#[tokio::test]
async fn a_delivery_waits_for_the_one_under_way_and_leaves_what_it_sent() {
    use crate::identity::{Identity, KeyPair};
    let root = tempfile::tempdir().unwrap();
    let hub = crate::stand_in::hub(&root, shoal_core::config::Config::default()).await;
    let key = Identity::new(&KeyPair::generate().unwrap()).unwrap().public;
    let laptop = (hub.store)
        .write(move |tx| crate::members::join(tx, "laptop", &key))
        .await
        .unwrap();
    let expired = Expired {
        from: None,
        machine: "desk".into(),
        summary: "a message".into(),
        queued_at: UnixTime::now(),
        outcome: HeldOutcome::Unconfirmed,
    };
    let held = Held {
        call: Call::Expired { expired },
        ..held("a message")
    };
    let under_way = (hub.claim(ClaimKind::HubDelivery, laptop.as_str()))
        .await
        .unwrap();
    let to = laptop.clone();
    (hub.store)
        .write(move |tx| {
            let now = UnixTime::now();
            push(tx, &to, &held, now, now + LIFETIME)?;
            claim_first(tx, &to, now, &HashSet::new()).map(drop)
        })
        .await
        .unwrap();

    let daemon = crate::stand_in::StandIn::default();
    let mut delivering = std::pin::pin!(hub.deliver_held(&daemon, Recipient::Link(&laptop)));
    tokio::select! {
        _ = &mut delivering => panic!("delivered while another delivery was under way"),
        () = guard("a refused claim", hub.claims.refused.notified()) => {}
    }
    assert_eq!(sent(&hub, &laptop).await, [true]);
    under_way.release().await.unwrap();
    guard("the delivery", delivering).await;
    assert_eq!(sent(&hub, &laptop).await, Vec::<bool>::new());
}

#[test]
fn the_calls_taken_since_a_time_include_those_taken_then() {
    let held = |call: &'static str, at: i64| (call, UnixTime::from_seconds(at));
    let calls = vec![held("before", 4), held("then", 5), held("after", 6)];
    assert_eq!(
        taken_since(calls, UnixTime::from_seconds(5)),
        ["then", "after"]
    );
}

pub(super) fn stored() -> Vec<StoredHeld> {
    let laptop = || MemberId::from("laptop".to_owned());
    let held = |seq, sender_space: Option<&str>, to| StoredHeld {
        seq,
        to,
        call: crate::kept_messages::kept_by(
            sender_space.map(|_| "0.26.1"),
            &json!({"tell": {"told": {}}}),
        ),
        sender: MemberId::from("desk".to_owned()),
        sender_space: sender_space.map(|space| SpaceId::from(space.to_owned())),
        summary: "a call".to_owned(),
        queued_at: UnixTime::from_seconds(1),
        expires_at: UnixTime::from_seconds(604_801),
    };
    vec![
        held(1, Some("space-0"), Bound::Machine(laptop())),
        held(2, None, Bound::Delivering(laptop())),
        held(
            3,
            None,
            Bound::Space {
                space: SpaceId::from("plan"),
                sent_to: laptop(),
            },
        ),
    ]
}

#[tokio::test]
async fn a_claimed_event_retries_after_restart_and_a_refusal_reaches_the_senders_user() -> Result<()>
{
    use shoal_protocol::hub::notices::{Fallback, NoticeId};
    let root = tempfile::tempdir()?;
    let config = shoal_core::config::Config::from_toml("[machine.hub]\nenabled=true")?;
    let hub = crate::stand_in::hub(&root, config).await;
    let sender = hub.own_member().await?;
    let target = MemberId::from("desk".to_owned());
    let desk = target.clone();
    let own = sender.clone();
    hub.store
        .write(move |tx| {
            crate::test_support::record_machine(
                tx,
                "desk",
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            )?;
            list(tx, "desk", "coordinator");
            let event = Notice::Event {
                told: crate::telling::tests::told(&[]),
                fallback: Fallback::User,
            };
            let call = Call::DeliverNotice {
                id: NoticeId {
                    sender: own.clone(),
                    number: 7,
                },
                notice: event,
            };
            let pending = Held {
                sender: own,
                call,
                ..held("an event")
            };
            let now = UnixTime::now();
            push(tx, &desk, &pending, now, now + LIFETIME)?;
            assert!(claim_first(tx, &desk, now, &HashSet::new())?.is_some());
            Ok(())
        })
        .await?;
    let daemon = crate::stand_in::StandIn::default()
        .without_spaces()
        .telling_user(&hub.notifications);
    hub.deliver_held(&daemon, Recipient::Link(&target)).await;
    assert_eq!(sent(&hub, &target).await, [false]);
    let link = crate::test_support::answering(|_| Reply::Failed {
        message: "no agent".into(),
    });
    let registration = hub.links.register(&target, "desk").unwrap();
    registration.serve_calls(link.opener.clone());
    hub.deliver_held(&daemon, Recipient::Link(&target)).await;
    let pending = held_calls(&hub.store.state());
    let [
        (
            recipient,
            Call::DeliverNotice {
                id,
                notice: Notice::Event { told, fallback },
            },
        ),
    ] = pending.as_slice()
    else {
        panic!("{pending:?}");
    };
    assert_eq!(recipient, &sender);
    assert_eq!(id.number, 7);
    assert_eq!(*fallback, Fallback::Log);
    assert_eq!(told.above, SpaceId::root());
    let exiting = hub.gates.keep_for_exit(hub.gates.quiesce().await);
    hub.deliver_held_here(&daemon).await;
    assert_eq!(sent(&hub, &sender).await, [false]);
    assert!(hub.notifications.list(false, 10).await?.is_empty());
    drop(exiting);
    hub.deliver_held_here(&daemon).await;
    assert!(held_calls(&hub.store.state()).is_empty());
    assert_eq!(hub.notifications.list(false, 10).await?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn a_replaced_link_cannot_consume_the_new_links_delivery_wake() -> Result<()> {
    use futures_util::FutureExt as _;
    let root = tempfile::tempdir()?;
    let hub = crate::stand_in::hub(&root, shoal_core::config::Config::default()).await;
    let member = MemberId::from("laptop");
    let deliveries = hub.deliveries.of(&member);
    let previous = deliveries.notified();
    tokio::pin!(previous);
    assert_eq!(previous.as_mut().now_or_never(), None);
    let current = deliveries.notified();
    hub.wake_delivery(&member);
    assert_eq!(current.now_or_never(), Some(()));
    Ok(())
}

#[tokio::test]
async fn waiting_for_an_openers_order_only_holds_back_that_openers_changes() -> Result<()> {
    use shoal_protocol::hub::notices::{NoticeId, ThreadChange};
    use std::sync::Mutex;
    let root = tempfile::tempdir()?;
    let hub = crate::stand_in::hub(&root, Default::default()).await;
    let target = MemberId::from("desk");
    let desk = target.clone();
    hub.store
        .write(move |tx| {
            crate::test_support::record_machine(
                tx,
                "desk",
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            )?;
            let now = UnixTime::now();
            for (number, opener, change) in [
                (1, "chat", ThreadChange::Completed),
                (2, "chat", ThreadChange::Undone),
                (3, "other", ThreadChange::Completed),
            ] {
                let call = Call::DeliverNotice {
                    id: NoticeId {
                        sender: MemberId::from("laptop"),
                        number,
                    },
                    notice: Notice::Threads {
                        opener: SpaceId::from(opener),
                        order: None,
                        change,
                    },
                };
                let pending = Held {
                    call,
                    ..held("thread change")
                };
                push(tx, &desk, &pending, now, now + LIFETIME)?;
            }
            push(tx, &desk, &held("independent alert"), now, now + LIFETIME)
        })
        .await?;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let attempts = seen.clone();
    let link = crate::test_support::answering(move |call| {
        let number = match call {
            Call::DeliverNotice { id, .. } => id.number,
            Call::Tell { .. } => 4,
            _ => panic!("{call:?}"),
        };
        let mut sent = attempts.lock().unwrap();
        sent.push(number);
        if sent.len() == 1 {
            Reply::RetryNotice
        } else {
            Reply::Delivered
        }
    });
    let registration = hub.links.register(&target, "desk").unwrap();
    registration.serve_calls(link.opener.clone());
    let daemon = crate::stand_in::StandIn::default();
    let mut retries = delivery::order_retries();
    let delay = hub
        .delivery_delay(&daemon, Recipient::Link(&target), &mut retries)
        .await;
    assert!(delay < SWEEP, "{delay:?}");
    assert_eq!(*seen.lock().unwrap(), [1, 3, 4]);
    assert_eq!(sent(&hub, &target).await, [false, false]);
    let delay = hub
        .delivery_delay(&daemon, Recipient::Link(&target), &mut retries)
        .await;
    assert_eq!(delay, SWEEP);
    assert_eq!(*seen.lock().unwrap(), [1, 3, 4, 1, 2]);
    assert!(held_calls(&hub.store.state()).is_empty());
    Ok(())
}

#[tokio::test]
async fn an_event_passed_on_says_whether_it_still_goes_past_the_acting_party() -> Result<()> {
    use shoal_protocol::hub::notices::{Fallback, NoticeId};
    let root = tempfile::tempdir()?;
    let config = shoal_core::config::Config::from_toml("[machine.hub]\nenabled=true")?;
    let hub = crate::stand_in::hub(&root, config).await;
    let own = hub.own_member().await?;
    let pending = hub
        .store
        .write(move |tx| {
            list(tx, own.as_str(), "coordinator");
            let mut told = crate::telling::tests::told(&[]);
            told.past_acting = true;
            let call = Call::DeliverNotice {
                id: NoticeId {
                    sender: own.clone(),
                    number: 7,
                },
                notice: Notice::Event {
                    told,
                    fallback: Fallback::Log,
                },
            };
            let pending = Held {
                sender: own.clone(),
                call,
                ..held("an event")
            };
            let now = UnixTime::now();
            push(tx, &own, &pending, now, now + LIFETIME)?;
            let (seq, _) = claim_first(tx, &own, now, &HashSet::new())?.unwrap();
            let onward = Onward {
                above: SpaceId::root(),
                past_acting: false,
            };
            continue_event(tx, seq, &own, Some(onward))?;
            Ok(held_calls(&tx.state()))
        })
        .await?;
    let [
        (
            _,
            Call::DeliverNotice {
                notice: Notice::Event { told, .. },
                ..
            },
        ),
    ] = pending.as_slice()
    else {
        panic!("{pending:?}");
    };
    assert_eq!((&told.above, told.past_acting), (&SpaceId::root(), false));
    Ok(())
}

#[test]
fn a_refused_announcement_goes_back_to_its_sender_and_a_refused_return_is_logged() {
    use super::delivery::{Disposition, disposition};
    use shoal_protocol::hub::notices::{Fallback, HandBack, NoticeId};
    let hand_back = HandBack {
        approval: "request".into(),
        decider: SpaceId::from("far"),
    };
    let event = |fallback| Call::DeliverNotice {
        id: NoticeId {
            sender: MemberId::from("desk".to_owned()),
            number: 1,
        },
        notice: Notice::Event {
            told: crate::telling::tests::told(&[]),
            fallback,
        },
    };
    let refused = || Err(anyhow::anyhow!("space far has no agent to tell"));
    let announced = event(Fallback::HandBack(Box::new(hand_back.clone())));
    assert_eq!(
        disposition(&announced, refused()),
        Disposition::Continue(None)
    );
    let returned = disposition(
        &event(Fallback::RefusedAnnouncement(Box::new(hand_back))),
        refused(),
    );
    assert!(matches!(returned, Disposition::Refused(_)), "{returned:?}");
}
