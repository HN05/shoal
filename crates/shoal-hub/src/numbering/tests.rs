use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::numbering::Numbering;

use super::{keep_spares, may_renumber, next, spend, take_for_pool};

#[test]
fn a_number_sent_to_the_pool_is_taken_from_the_spares_before_the_answer() {
    let mut db = crate::test_support::with_machines(&["desk"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let numbering = Numbering {
        spares: vec![4.into(), 5.into()],
        ..Numbering::default()
    };
    keep_spares(&tx, &numbering).unwrap();
    let pooled = take_for_pool(&tx, &SpaceId::from("pooled".to_owned())).unwrap();
    assert_eq!(pooled, Some(4.into()));
    let local = next(&tx, &SpaceId::from("local".to_owned())).unwrap();
    assert_eq!(local, Some(5.into()), "a space here takes another spare");
}

#[test]
fn an_answer_written_before_the_pool_took_a_spare_keeps_it_spent() {
    let mut db = crate::test_support::with_machines(&["desk"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let spares = |numbers: &[u32]| Numbering {
        spares: numbers.iter().map(|&number| number.into()).collect(),
        ..Numbering::default()
    };
    keep_spares(&tx, &spares(&[4, 5])).unwrap();
    take_for_pool(&tx, &SpaceId::from("pooled".to_owned())).unwrap();
    keep_spares(&tx, &spares(&[4, 5])).unwrap();
    let local = next(&tx, &SpaceId::from("local".to_owned())).unwrap();
    assert_eq!(
        local,
        Some(5.into()),
        "the stale answer gives 4 back to no one"
    );
    keep_spares(&tx, &spares(&[5, 6])).unwrap();
    keep_spares(&tx, &spares(&[4, 5])).unwrap();
    let again = next(&tx, &SpaceId::from("later".to_owned())).unwrap();
    assert_eq!(again, Some(5.into()), "4 stays spent whatever answers come");
}

#[test]
fn a_space_here_takes_a_number_above_one_spent_on_the_pool_once_spares_run_out() {
    let mut db = crate::test_support::with_machines(&["desk"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let numbering = Numbering {
        spares: vec![11.into()],
        ..Numbering::default()
    };
    keep_spares(&tx, &numbering).unwrap();
    let pooled = take_for_pool(&tx, &SpaceId::from("pooled".to_owned())).unwrap();
    assert_eq!(pooled, Some(11.into()));
    let local = next(&tx, &SpaceId::from("local".to_owned())).unwrap();
    assert_eq!(local, Some(12.into()));
}

#[test]
fn a_number_taken_above_the_spares_stays_spent_across_a_stale_answer() {
    let mut db = crate::test_support::with_machines(&["desk"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let none = Numbering::default();
    keep_spares(&tx, &none).unwrap();
    let pooled = take_for_pool(&tx, &SpaceId::from("pooled".to_owned())).unwrap();
    assert_eq!(pooled, Some(1.into()));
    keep_spares(&tx, &none).unwrap();
    let local = next(&tx, &SpaceId::from("local".to_owned())).unwrap();
    assert_eq!(local, Some(2.into()));
}

#[test]
fn a_returned_space_s_number_stays_held_after_its_record_goes() {
    let mut db = crate::test_support::with_machines(&["desk"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    keep_spares(&tx, &Numbering::default()).unwrap();
    spend(&tx, 7.into()).unwrap();
    let local = next(&tx, &SpaceId::from("local".to_owned())).unwrap();
    assert_eq!(
        local,
        Some(8.into()),
        "a space here takes no number a return holds"
    );
}

#[test]
fn only_a_number_taken_above_the_spares_may_change_once_the_hub_lists_it() {
    let mut db = crate::test_support::with_machines(&["desk"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    assert!(
        !may_renumber(&tx.state(), 1.into()),
        "a machine that numbers its spaces itself keeps its numbers"
    );
    let numbering = Numbering {
        spares: vec![4.into()],
        ..Numbering::default()
    };
    keep_spares(&tx, &numbering).unwrap();
    assert!(
        !may_renumber(&tx.state(), 4.into()),
        "the hub keeps 4 for it"
    );
    assert!(
        may_renumber(&tx.state(), 5.into()),
        "another machine may hold 5"
    );
}
