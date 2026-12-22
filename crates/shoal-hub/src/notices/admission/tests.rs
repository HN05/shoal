use super::*;
use crate::telling::tests::told;
use shoal_protocol::hub::notices::HandBack;

fn id() -> NoticeId {
    NoticeId {
        sender: MemberId::from("desk"),
        number: 3,
    }
}

fn snapshot() -> Snapshot {
    Snapshot {
        machines: vec![
            (id().sender, "Desk".into()),
            (MemberId::from("hub"), "Hub".into()),
            (MemberId::from("laptop"), "Laptop".into()),
        ],
        last: 2,
        target: None,
        former_owner: None,
    }
}

fn completion() -> Notice {
    Notice::Threads {
        order: None,
        change: shoal_protocol::hub::notices::ThreadChange::Completed,
        opener: SpaceId::from("gone"),
    }
}

#[test]
fn only_a_new_notice_from_a_current_member_reaches_the_other_machines() {
    let mut revoked = snapshot();
    revoked.machines.remove(0);
    assert!(matches!(
        decide(revoked, id(), completion()),
        Decision::Revoked
    ));
    let duplicate = Snapshot {
        last: id().number,
        ..snapshot()
    };
    assert!(matches!(
        decide(duplicate, id(), completion()),
        Decision::Duplicate
    ));

    let Decision::Queue {
        accepted,
        held,
        recipients,
    } = decide(snapshot(), id(), completion())
    else {
        panic!("expected a broadcast");
    };
    assert_eq!(accepted.number, id().number);
    assert_eq!(
        recipients,
        [MemberId::from("hub"), MemberId::from("laptop")]
    );
    let Call::DeliverNotice {
        id: queued,
        notice: Notice::Threads { opener, .. },
    } = held.call
    else {
        panic!("expected a thread change");
    };
    assert_eq!(queued, id());
    assert_eq!(opener, SpaceId::from("gone"));
}

#[test]
fn an_exact_event_cannot_follow_a_pooled_space_to_its_parent() {
    let mut event = told(&[]);
    event.exact = true;
    let target = Some(Target {
        above: SpaceId::from("parent"),
        owner: MemberId::from("hub"),
    });
    let notice = Notice::Event {
        told: event.clone(),
        fallback: Fallback::Log,
    };
    let Decision::NoRoute(accepted, space) = decide(
        Snapshot {
            target,
            ..snapshot()
        },
        id(),
        notice,
    ) else {
        panic!("expected no route");
    };
    assert_eq!(space, event.above);
    assert_eq!(accepted.number, id().number);
}

#[test]
fn the_fallback_to_the_senders_user_preserves_the_alert_identity() {
    let mut original = told(&[]);
    original.for_user = false;
    let notice = Notice::Event {
        told: original.clone(),
        fallback: Fallback::User,
    };
    let Decision::Queue {
        held, recipients, ..
    } = decide(snapshot(), id(), notice)
    else {
        panic!("expected a fallback");
    };
    assert_eq!(recipients, [id().sender]);
    let Call::DeliverNotice {
        notice: Notice::Event { told, fallback },
        ..
    } = held.call
    else {
        panic!("expected an event");
    };
    assert_eq!(told.above, SpaceId::root());
    assert!(told.for_user);
    assert_eq!(told.delivery, original.delivery);
    assert_eq!(fallback, Fallback::Log);
}

#[test]
fn a_refused_hand_back_returns_to_its_sender_once() {
    let hand_back = HandBack {
        approval: "request".into(),
        decider: SpaceId::from("far"),
    };
    let notice = Notice::Event {
        told: told(&[]),
        fallback: Fallback::HandBack(Box::new(hand_back.clone())),
    };
    let Decision::Queue {
        held, recipients, ..
    } = decide(snapshot(), id(), notice)
    else {
        panic!("expected the hand back to return");
    };
    assert_eq!(recipients, [id().sender]);
    let Call::DeliverNotice {
        notice: Notice::Event { told, mut fallback },
        ..
    } = held.call
    else {
        panic!("expected an event");
    };
    assert_eq!(told.above, SpaceId::root());
    assert_eq!(fallback, Fallback::RefusedAnnouncement(Box::new(hand_back)));
    let mut again = told.clone();
    assert_eq!(
        event_target(None, Some(&id().sender), &mut again, &mut fallback),
        None
    );
}
