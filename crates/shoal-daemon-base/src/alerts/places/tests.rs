use super::*;
use shoal_store::test_support::{migrated_with, write};

pub(super) fn sequences() -> Vec<Sequence> {
    vec![Sequence { last: 7 }]
}

#[test]
fn places_go_on_from_the_last_one_taken() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let first = next(&tx)?;
    assert_eq!((first, next(&tx)?), (first, first + 1));
    Ok(())
}
