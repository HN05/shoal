use super::super::{About, AlertKind, record, retract_unread};
use super::*;
use shoal_protocol::alerts::{AlertCopy, MarkedAlert};
use shoal_store::test_support::{migrated_with, write_with};

fn message() -> NewAlert {
    NewAlert::shoal(AlertKind::Message, About::default(), "Rebase".into())
}

/// The copy of the alert that `desk` numbers `number`.
fn copy(number: i64) -> AlertCopy {
    AlertCopy {
        number,
        delivery: DeliveryId::from(format!("desk:{number}")),
        owner: MemberId::from("desk"),
    }
}

/// Have the space `recipient` join the alert at `place`.
fn joined(tx: &Write<'_>, place: i64, recipient: &str) -> Result<i64> {
    let alert = NewAlert {
        joins: Some(place),
        ..message()
    };
    super::super::insert(tx, Some(&recipient.into()), &alert, false)
}

fn place_of(tx: &Write<'_>, copy: &AlertCopy) -> i64 {
    match open_copy(tx, &message(), copy) {
        OpenedCopy::At(place) => place,
        refused => panic!("{refused:?}"),
    }
}

fn recipients(tx: &Write<'_>, id: i64) -> Vec<String> {
    let state = tx.state();
    (receipts::receipts(&state, id).iter())
        .filter_map(|received| Some(received.recipient()?.to_string()))
        .collect()
}

#[test]
fn a_set_s_members_receive_one_alert_which_each_reads_on_its_own() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let place = open(&tx, &message())?;
    let [first, second] = [joined(&tx, place, "a")?, joined(&tx, place, "b")?];
    assert_eq!(first, second);
    let marked = MarkedAlert {
        id: first,
        seq: place,
    };
    super::super::mark_read(&tx, Some(&"a".into()), marked);
    let state = tx.state();
    let unread = |space: &str| receipts::unread_of(&state, Some(&space.into())).len();
    assert_eq!([unread("a"), unread("b")], [0, 1]);
    Ok(())
}

#[test]
fn a_withdrawn_alert_stays_for_the_members_that_read_it() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let place = open(&tx, &message())?;
    for member in ["a", "b", "c"] {
        joined(&tx, place, member)?;
    }
    let id = record::at_place(&tx.state(), place).unwrap().id;
    let marked = MarkedAlert { id, seq: place };
    super::super::mark_read(&tx, Some(&"b".into()), marked);
    assert!(retract_unread(&tx, marked));
    assert_eq!(recipients(&tx, id), ["b"]);
    assert!(!retract_unread(&tx, marked));
    Ok(())
}

#[test]
fn members_join_an_alert_that_the_hub_renumbered_meanwhile() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let place = open(&tx, &message())?;
    let first = joined(&tx, place, "a")?;
    numbering::renumber(&tx, first, 40);
    assert_eq!(joined(&tx, place, "b")?, 40);
    assert_eq!(recipients(&tx, 40), ["a", "b"]);
    Ok(())
}

#[test]
fn an_alert_no_member_took_leaves_nothing() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let place = open(&tx, &message())?;
    close(&tx, place);
    assert!(record::records(&tx.state()).is_empty());
    assert!(joined(&tx, place, "a").is_err());
    Ok(())
}

#[test]
fn a_set_s_alert_replaces_the_identical_one_a_member_has_not_read() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let member = SpaceId::from("a");
    let delivered = NewAlert {
        delivery: Some("desk:3".into()),
        wakes: true,
        ..message()
    };
    let earlier = super::super::insert(&tx, Some(&member), &delivered, true)?;
    super::super::record_delivery(&tx, &delivered, earlier);
    let place = open(&tx, &message())?;
    let id = join_instead(&tx, earlier, &member, &message(), place, false)?;

    let state = tx.state();
    let unread = receipts::unread_of(&state, Some(&member));
    let [received] = unread.as_slice() else {
        panic!("{unread:?}");
    };
    assert_eq!(received.id, id);
    assert!(received.wakes && received.for_user);
    assert_eq!(super::super::delivered(&state, &delivered), Some(id));
    Ok(())
}

#[test]
fn a_replaced_copy_is_withdrawn_apart_from_the_one_that_replaced_it() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let member = SpaceId::from("a");
    let [earlier, later] = [copy(70), copy(71)];
    let [first, second] = [&earlier, &later].map(|copy| place_of(&tx, copy));
    joined(&tx, first, "a")?;
    assert_eq!(
        join_instead(&tx, 70, &member, &message(), second, false)?,
        71
    );
    let state = tx.state();
    let withdrawn =
        [earlier, later].map(|copy| copy_of(&state, &copy.delivery).map(|kept| kept.id));
    assert_ne!(withdrawn[0], Some(71));
    assert_eq!(withdrawn[1], Some(71));
    Ok(())
}

#[test]
fn a_delivery_that_comes_again_finds_its_copy() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let copy = copy(70);
    place_of(&tx, &copy);
    assert_eq!(open_copy(&tx, &message(), &copy), OpenedCopy::Kept(70));
    let kept = copy_of(&tx.state(), &copy.delivery).map(|copy| copy.id);
    assert_eq!(kept, Some(70));
    Ok(())
}

#[test]
fn a_copy_that_comes_after_its_withdrawal_reaches_nobody() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let (unseen, kept) = (copy(70), copy(71));
    open_copy(&tx, &message(), &kept);
    for copy in [&unseen, &kept] {
        withdraw_copy(&tx, copy.delivery.clone());
        assert_eq!(open_copy(&tx, &message(), copy), OpenedCopy::Withdrawn);
    }
    assert!(copy_of(&tx.state(), &unseen.delivery).is_none());
    Ok(())
}

#[test]
fn a_copy_takes_the_number_only_of_an_alert_that_needs_it_no_more() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    Kept::seeded(1, "a", "read").marked_read().seed(&tx);
    Kept::seeded(2, "a", "unread").seed(&tx);
    Kept::seeded(3, "a", "elsewhere").marked_read().seed(&tx);
    send_to_machine(&tx, 3, &"laptop".into(), "here:1".into())?;
    let opened =
        [1, 2, 3].map(|number| open_copy(&tx, &message(), &copy(number)) != OpenedCopy::NumberHeld);
    assert_eq!(opened, [true, false, false]);
    Ok(())
}

#[test]
fn an_alert_sent_to_machines_stays_until_each_gave_its_copies_back() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let place = open(&tx, &message())?;
    let [laptop, desk] = ["laptop", "desk"].map(MemberId::from);
    let (id, first) = send_to_machine(&tx, place, &laptop, "here:1".into())?;
    let (_, second) = send_to_machine(&tx, place, &desk, "here:2".into())?;
    assert_eq!(first, second);
    let mut left = Vec::new();
    for machine in [&laptop, &desk] {
        returned_from(&tx, place, machine, Vec::new());
        left.push(record::get(&tx.state(), id).is_some());
    }
    assert_eq!(left, [true, false]);
    Ok(())
}

fn reader(id: &str) -> AlertRecipient {
    AlertRecipient {
        number: None,
        id: id.into(),
        name: None,
    }
}

#[test]
fn an_alert_needs_its_number_until_the_other_machines_returned_their_copies() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    Kept::seeded(3, "a", "read").marked_read().seed(&tx);
    let holds = || holds_number(&tx.state(), record::get(&tx.state(), 3).unwrap());
    let [laptop, desk] = ["laptop", "desk"].map(MemberId::from);
    let (_, delivery) = send_to_machine(&tx, 3, &laptop, "here:1".into())?;
    send_to_machine(&tx, 3, &desk, "here:2".into())?;
    let mut held = vec![holds()];
    for (machine, read_by) in [(&laptop, "b"), (&desk, "c")] {
        let place = sent_under(&tx.state(), &delivery).unwrap().seq;
        returned_from(&tx, place, machine, vec![reader(read_by)]);
        held.push(holds());
    }
    assert_eq!(held, [true, true, false]);
    let state = tx.state();
    let kept = record::get(&state, 3).unwrap();
    assert_eq!(kept.read_elsewhere(), [reader("b"), reader("c")]);
    Ok(())
}

#[test]
fn an_alert_that_was_only_read_elsewhere_stays() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let place = open(&tx, &message())?;
    let laptop = MemberId::from("laptop");
    let (id, _) = send_to_machine(&tx, place, &laptop, "here:1".into())?;
    returned_from(&tx, place, &laptop, vec![reader("b")]);
    assert!(record::get(&tx.state(), id).is_some());
    Ok(())
}

#[test]
fn a_copy_is_returned_once_nobody_here_has_it_unread() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let to_return = || -> Vec<i64> {
        let state = tx.state();
        copies_to_return(&state)
            .iter()
            .map(|kept| kept.id)
            .collect()
    };
    let [read, refused] = [copy(70), copy(71)];
    let place = place_of(&tx, &read);
    joined(&tx, place, "a")?;
    joined(&tx, place, "b")?;
    place_of(&tx, &refused);
    assert_eq!(to_return(), [71]);
    let marked = MarkedAlert { id: 70, seq: place };
    super::super::mark_read(&tx, Some(&"a".into()), marked);
    assert_eq!(to_return(), [71]);
    super::super::retract_unread_of(&tx, marked, Some(&"b".into()));
    assert_eq!(to_return(), [70, 71]);

    for copy in [&read, &refused] {
        copy_returned(&tx, &copy.delivery);
    }
    assert!(to_return().is_empty());
    let state = tx.state();
    let kept = record::records(&state);
    let [kept] = kept.as_slice() else {
        panic!("{kept:?}");
    };
    assert_eq!((kept.id, kept.owner()), (70, Some(&read.owner)));
    assert!(!holds_number(&state, kept));
    Ok(())
}

#[test]
fn a_withdrawn_or_replaced_copy_stays_until_its_owner_knows() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let [withdrawn, replaced, later] = [copy(70), copy(71), copy(72)];
    for (copy, member) in [(&withdrawn, "a"), (&replaced, "b")] {
        let place = place_of(&tx, copy);
        joined(&tx, place, member)?;
    }
    retract_unread_of_copy(&tx, &withdrawn);
    let place = place_of(&tx, &later);
    join_instead(&tx, 71, &"b".into(), &message(), place, false)?;
    let state = tx.state();
    let returning: Vec<i64> = (copies_to_return(&state).iter())
        .map(|kept| kept.id)
        .collect();
    assert_eq!(returning, [70, 71]);
    Ok(())
}

fn retract_unread_of_copy(tx: &Write<'_>, copy: &AlertCopy) {
    let state = tx.state();
    let kept = copy_of(&state, &copy.delivery).unwrap();
    let marked = MarkedAlert {
        id: kept.id,
        seq: kept.seq,
    };
    assert!(retract_unread(tx, marked));
}
