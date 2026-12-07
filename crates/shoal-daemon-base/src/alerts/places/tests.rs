use super::*;
use anyhow::Result;
use shoal_store::test_support::{migrated_with, write_with};

pub(super) fn sequences() -> Vec<Sequence> {
    vec![Sequence {
        last: 7,
        highest: 9,
    }]
}

#[test]
fn places_go_on_from_the_last_one_taken() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let (_, first) = next(&tx, Some(5));
    assert_eq!(next(&tx, Some(6)).1, first + 1);
    Ok(())
}

#[test]
fn the_store_numbers_above_every_number_an_alert_took() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    next(&tx, Some(20));
    assert_eq!(next(&tx, None).0, 21);
    assert_eq!(highest(&tx.state()), 21);
    Ok(())
}
