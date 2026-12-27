use super::super::Kept;
use super::*;
use anyhow::Result;
use shoal_store::test_support::{migrated_with, write_with};

const USER: &str = SpaceId::ROOT;

/// The alerts left.
fn left(tx: &Write<'_>) -> Vec<i64> {
    let state = tx.state();
    record::records(&state).iter().map(|kept| kept.id).collect()
}

#[test]
fn only_an_unread_alert_at_its_sequence_is_retracted() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    Kept::seeded(1, USER, "one").seed(&tx);
    Kept::seeded(2, USER, "two").marked_read().seed(&tx);
    let retracted = [
        retract_unread(&tx, MarkedAlert { id: 1, seq: 7 }),
        retract_unread(&tx, MarkedAlert { id: 2, seq: 2 }),
        retract_unread(&tx, MarkedAlert { id: 1, seq: 1 }),
    ];
    assert_eq!(retracted, [false, false, true]);
    assert_eq!(left(&tx), [2]);
    Ok(())
}

#[test]
fn alerts_about_a_subject_are_retracted_only_for_their_recipient() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    Kept::seeded(1, "a", "one").about("thread").seed(&tx);
    Kept::seeded(2, "a", "two")
        .about("thread")
        .marked_read()
        .seed(&tx);
    Kept::seeded(3, USER, "three").about("thread").seed(&tx);
    Kept::seeded(4, "a", "four").about("other").seed(&tx);
    Kept::seeded(5, "a", "five").about("thread").seed(&tx);
    let a = SpaceId::from("a");
    let retracted = [
        retract_unread_about(&tx, "thread", Some(&a)),
        retract_unread_about(&tx, "thread", Some(&a)),
    ];
    assert_eq!(retracted, [true, false]);
    assert_eq!(left(&tx), [2, 3, 4]);
    assert!(retract_unread_about(&tx, "thread", None));
    assert_eq!(left(&tx), [2, 4]);
    Ok(())
}
