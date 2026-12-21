use super::*;
use shoal_protocol::hub::notices::ThreadChange;

#[test]
fn a_deferred_change_uses_its_original_number_until_the_sender_regains_ownership()
-> anyhow::Result<()> {
    let mut db = crate::test_support::with_machines(&[]);
    let tx = crate::test_support::write(&mut db)?;
    let opener = SpaceId::from("plan");
    let sender = MemberId::from("desk");
    let original = NoticeId {
        sender: sender.clone(),
        number: 7,
    };
    let pending = [(opener.clone(), vec![original])].into();
    crate::notices::observe(&tx, 20);
    crate::notices::reservations::for_report(&tx, pending, &[], &[])?;
    take_over(&tx, &opener, &sender, 10);
    let id = NoticeId { sender, number: 22 };
    let notice = Notice::Threads {
        opener: opener.clone(),
        order: Some(21),
        change: ThreadChange::Completed,
    };
    let previous = former_owner(&tx.state(), &id, &notice).unwrap();
    assert_eq!((previous.through, previous.issued), (10, Some(7)));
    resume(&tx, &opener, &id.sender);
    assert!(former_owner(&tx.state(), &id, &notice).is_none());
    Ok(())
}

#[test]
fn a_second_takeover_preserves_the_first_divergence() {
    let ranges = [(10, 20), (24, 28)];
    for (issued, expected) in [
        (10, None),
        (11, Some(10)),
        (20, Some(10)),
        (21, None),
        (24, None),
        (25, Some(24)),
        (28, Some(24)),
        (29, None),
    ] {
        assert_eq!(
            rejected_after(None, &ranges, Some(issued)),
            expected,
            "{issued}"
        );
    }
    assert_eq!(rejected_after(Some(40), &ranges, Some(11)), Some(10));
    assert_eq!(rejected_after(Some(40), &ranges, Some(35)), Some(40));
}
