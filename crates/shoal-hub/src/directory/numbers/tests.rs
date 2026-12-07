use rusqlite::Connection;
use serde_json::json;
use shoal_protocol::hub::directory::{Report, SpaceSummary};

use super::*;

fn database() -> Connection {
    crate::test_support::with_machines(&["desk", "laptop"])
}

fn space(id: &str, number: u32) -> SpaceSummary {
    serde_json::from_value(json!({"id": id, "number": number, "name": id, "status": "working"}))
        .unwrap()
}

/// `member`'s report of `spaces` as they changed, and the numbering the
/// hub answers it with.
fn report(db: &mut Connection, member: &str, spaces: Vec<SpaceSummary>) -> Numbering {
    let member = MemberId::from(member.to_owned());
    let tx = crate::test_support::write(db).unwrap();
    let changes = Report::Changes {
        changed: spaces,
        removed: Vec::new(),
    };
    super::super::records::apply(&tx, &member, changes).unwrap();
    let numbering = kept_for(&tx, &member, Revision::default()).unwrap();
    tx.commit().unwrap();
    numbering
}

/// `member`'s report of the numbers it holds without a space, and the
/// numbering the hub answers it with.
fn report_reserved(db: &mut Connection, member: &str, reserved: &[u32]) -> Numbering {
    let member = MemberId::from(member.to_owned());
    let tx = crate::test_support::write(db).unwrap();
    reserve_held(&tx, &member, &numbers(reserved)).unwrap();
    replace_held(&tx, &member).unwrap();
    settle_reserved(&tx, &member).unwrap();
    let numbering = kept_for(&tx, &member, Revision::default()).unwrap();
    tx.commit().unwrap();
    numbering
}

fn reserved_renumbering(from: u32, to: u32) -> ReservedRenumbering {
    ReservedRenumbering {
        from: SpaceNumber::new(from),
        to: SpaceNumber::new(to),
    }
}

fn renumbering(space: &str, number: u32) -> Renumbering {
    Renumbering {
        space: SpaceId::from(space.to_owned()),
        number: SpaceNumber::new(number),
    }
}

fn numbers(numbers: &[u32]) -> Vec<SpaceNumber> {
    numbers.iter().copied().map(SpaceNumber::new).collect()
}

#[test]
fn a_machine_keeps_spares_no_space_holds() {
    let mut db = database();
    let desk = report(&mut db, "desk", vec![space("a", 1), space("b", 3)]);
    assert_eq!(desk.spares, numbers(&[2, 4, 5]));
    assert_eq!(desk.renumbered, []);
    let laptop = report(&mut db, "laptop", Vec::new());
    assert_eq!(laptop.spares, numbers(&[6, 7, 8]));
    // A spare the machine numbered a space with is the space's, and the
    // hub keeps another.
    let desk = report(&mut db, "desk", vec![space("c", 2)]);
    assert_eq!(desk.spares, numbers(&[4, 5, 9]));
}

#[test]
fn a_space_whose_number_another_machine_held_first_is_renumbered() {
    let mut db = database();
    report(&mut db, "desk", vec![space("a", 1), space("b", 2)]);
    let laptop = report(&mut db, "laptop", vec![space("c", 2), space("d", 7)]);
    assert_eq!(laptop.renumbered, [renumbering("c", 6)]);
    // The space that held the number first keeps it, and so does the one
    // renumbered until it reports its new number.
    let desk = report(&mut db, "desk", vec![space("b", 2)]);
    assert_eq!(desk.renumbered, []);
    let laptop = report(&mut db, "laptop", vec![space("c", 2)]);
    assert_eq!(laptop.renumbered, [renumbering("c", 6)]);
    let laptop = report(&mut db, "laptop", vec![space("c", 6)]);
    assert_eq!(laptop.renumbered, []);
}

#[test]
fn a_space_with_another_machines_spare_is_renumbered() {
    let mut db = database();
    let desk = report(&mut db, "desk", Vec::new());
    assert_eq!(desk.spares, numbers(&[1, 2, 3]));
    // Numbered above its own highest while it could not reach the hub.
    let laptop = report(&mut db, "laptop", vec![space("a", 1)]);
    assert_eq!(laptop.renumbered, [renumbering("a", 4)]);
    let desk = report(&mut db, "desk", vec![space("b", 1)]);
    assert_eq!(
        (desk.spares, desk.renumbered),
        (numbers(&[2, 3, 8]), vec![])
    );
}

#[test]
fn a_space_that_ends_frees_the_number_kept_for_it() {
    let mut db = database();
    report(&mut db, "desk", vec![space("a", 1)]);
    report(&mut db, "laptop", vec![space("b", 1)]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let removed = Report::Changes {
        changed: Vec::new(),
        removed: vec![SpaceId::from("b".to_owned())],
    };
    let laptop = MemberId::from("laptop".to_owned());
    super::super::records::apply(&tx, &laptop, removed).unwrap();
    assert_eq!(
        Holders::read(&tx.state()).smallest_free(),
        SpaceNumber::new(5)
    );
    tx.commit().unwrap();
    let laptop = report(&mut db, "laptop", Vec::new());
    assert_eq!(laptop.renumbered, []);
}

#[test]
fn a_claimed_space_keeps_its_number_on_the_machine_that_claims_it() {
    let mut db = database();
    report(&mut db, "laptop", vec![space("a", 2)]);
    let (desk, id) = (MemberId::from("desk".to_owned()), SpaceId::from("a"));
    let tx = crate::test_support::write(&mut db).unwrap();
    super::super::space_claims::claim(&tx, &desk, &id).unwrap();
    assert_eq!(keep_for_claim(&tx, &desk, &id).unwrap(), Some(2.into()));
    // The machine it moves from may end it before the claiming machine
    // reports it, which leaves the number to the claiming machine.
    let removed = Report::Changes {
        changed: Vec::new(),
        removed: vec![id.clone()],
    };
    let laptop = MemberId::from("laptop".to_owned());
    super::super::records::apply(&tx, &laptop, removed).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        report(&mut db, "desk", Vec::new()).spares,
        numbers(&[5, 6, 7])
    );
    let desk = report(&mut db, "desk", vec![space("a", 2)]);
    assert_eq!(desk.renumbered, []);
}

#[test]
fn a_space_that_takes_its_machines_spare_ends_its_renumbering() {
    let mut db = database();
    report(&mut db, "desk", vec![space("a", 1)]);
    let laptop = report(&mut db, "laptop", vec![space("b", 1)]);
    assert_eq!(laptop.renumbered, [renumbering("b", 5)]);
    // However it came to take its machine's spare, it needs no other.
    assert_eq!(laptop.spares, numbers(&[6, 7, 8]));
    let laptop = report(&mut db, "laptop", vec![space("b", 6)]);
    assert_eq!(
        (laptop.spares, laptop.renumbered),
        (numbers(&[5, 7, 8]), vec![])
    );
}

#[test]
fn a_number_a_machine_holds_without_a_space_goes_to_no_other() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let desk = MemberId::from("desk".to_owned());
    reserve_held(&tx, &desk, &numbers(&[1, 2])).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        report(&mut db, "desk", Vec::new()).spares,
        numbers(&[3, 4, 5])
    );
    let laptop = report(&mut db, "laptop", vec![space("b", 1)]);
    assert_eq!(laptop.renumbered, [renumbering("b", 6)]);
    assert_eq!(laptop.spares, numbers(&[7, 8, 9]));
}

#[test]
fn what_the_hub_kept_for_a_machine_that_it_holds_without_a_space_is_replaced() {
    let mut db = database();
    report(&mut db, "desk", vec![space("a", 1)]);
    let laptop = report(&mut db, "laptop", vec![space("b", 1)]);
    assert_eq!(laptop.renumbered, [renumbering("b", 5)]);
    assert_eq!(laptop.spares, numbers(&[6, 7, 8]));
    // The laptop numbered spaces with 5 and 6 before it heard of them, and
    // removed them, which kept the numbers for their issue proposals.
    let member = MemberId::from("laptop".to_owned());
    let tx = crate::test_support::write(&mut db).unwrap();
    reserve_held(&tx, &member, &numbers(&[5, 6])).unwrap();
    replace_held(&tx, &member).unwrap();
    let laptop = kept_for(&tx, &member, Revision::default()).unwrap();
    assert_eq!(laptop.renumbered, [renumbering("b", 9)]);
    assert_eq!(laptop.spares, numbers(&[7, 8, 10]));
}

#[test]
fn a_copy_that_takes_its_ids_place_with_a_held_number_is_renumbered() {
    let mut db = database();
    report(&mut db, "desk", vec![space("a", 1)]);
    // The desk's spares are 2 to 4, and the laptop's copy of a has 2.
    let laptop = report(&mut db, "laptop", vec![space("a", 2)]);
    assert_eq!(laptop.renumbered, []);
    let tx = crate::test_support::write(&mut db).unwrap();
    let removed = Report::Changes {
        changed: Vec::new(),
        removed: vec![SpaceId::from("a")],
    };
    let desk = MemberId::from("desk".to_owned());
    super::super::records::apply(&tx, &desk, removed).unwrap();
    tx.commit().unwrap();
    let laptop = report(&mut db, "laptop", Vec::new());
    assert_eq!(laptop.renumbered, [renumbering("a", 1)]);
}

#[test]
fn a_number_a_machine_holds_for_its_copy_goes_to_none_of_its_spaces() {
    let mut db = database();
    report(&mut db, "desk", vec![space("a", 1)]);
    // The laptop's own b, reported first, takes the hub's new number 5
    // before the laptop's copy of a turns out to hold it.
    let member = MemberId::from("laptop".to_owned());
    let tx = crate::test_support::write(&mut db).unwrap();
    let changes = Report::Changes {
        changed: vec![space("b", 1), space("a", 5)],
        removed: Vec::new(),
    };
    super::super::records::apply(&tx, &member, changes).unwrap();
    replace_held(&tx, &member).unwrap();
    let laptop = kept_for(&tx, &member, Revision::default()).unwrap();
    assert_eq!(laptop.renumbered, [renumbering("b", 6)]);
    assert_eq!(laptop.spares, numbers(&[7, 8, 9]));
}

#[test]
fn a_reserved_number_another_machines_space_held_first_is_renumbered() {
    let mut db = database();
    report(&mut db, "desk", vec![space("a", 1), space("b", 2)]);
    // The laptop numbered a space 2 while it could not reach the hub, and
    // removed it, which kept the number for its issue proposals.
    let laptop = report_reserved(&mut db, "laptop", &[2]);
    assert_eq!(laptop.reserved, [reserved_renumbering(2, 6)]);
    assert_eq!(laptop.spares, numbers(&[7, 8, 9]));
    // The space that held the number first keeps it, and the reservation
    // keeps its new number until the laptop reports it.
    let desk = report(&mut db, "desk", vec![space("b", 2)]);
    assert_eq!(desk.renumbered, []);
    let laptop = report_reserved(&mut db, "laptop", &[2]);
    assert_eq!(laptop.reserved, [reserved_renumbering(2, 6)]);
    let laptop = report_reserved(&mut db, "laptop", &[6]);
    assert_eq!(
        (laptop.spares, laptop.reserved),
        (numbers(&[7, 8, 9]), vec![])
    );
}

#[test]
fn a_reservation_that_ends_frees_the_number_kept_for_it() {
    let mut db = database();
    report(&mut db, "desk", vec![space("a", 1)]);
    let laptop = report_reserved(&mut db, "laptop", &[1]);
    assert_eq!(laptop.reserved, [reserved_renumbering(1, 5)]);
    // The proposals that held the number were decided.
    let laptop = report_reserved(&mut db, "laptop", &[]);
    assert_eq!(laptop.reserved, []);
    let tx = crate::test_support::write(&mut db).unwrap();
    assert_eq!(
        Holders::read(&tx.state()).smallest_free(),
        SpaceNumber::new(5)
    );
}

#[test]
fn a_pooled_task_sent_before_its_machine_heard_its_spares_takes_a_free_number() {
    let mut db = database();
    report(&mut db, "desk", vec![space("a", 1)]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let laptop = MemberId::from("laptop".to_owned());
    let pooled = SpaceId::from("pooled".to_owned());
    let free = Holders::read(&tx.state()).smallest_free();
    let number = take_for_pool(&tx, &laptop, &pooled, SpaceNumber::default()).unwrap();
    assert_eq!(number, free, "space 0 is the user's");
}

pub(super) fn kept_numbers() -> Vec<KeptNumber> {
    let kept = |number, space: Option<&str>, reserved: Option<u32>| KeptNumber {
        number: SpaceNumber::new(number),
        member_id: MemberId::from("laptop".to_owned()),
        space_id: space.map(|space| SpaceId::from(space.to_owned())),
        reserved: reserved.map(SpaceNumber::new),
    };
    vec![
        kept(7, None, None),
        kept(8, Some("space-0"), None),
        kept(9, None, Some(5)),
    ]
}
