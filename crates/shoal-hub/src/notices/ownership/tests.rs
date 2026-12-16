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
