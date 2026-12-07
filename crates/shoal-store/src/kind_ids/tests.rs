use anyhow::Result;

use super::*;
use crate::test_kinds::{NoteWriter, PinWriter};
use crate::test_support::migrated;

pub(super) fn last_ids() -> Vec<LastId> {
    vec![LastId {
        kind: "hub_member_operations".to_owned(),
        id: 12,
    }]
}

#[test]
fn each_kind_numbers_its_records_on_from_the_last_id_it_gave() -> Result<()> {
    let mut db = migrated()?;
    moved(&db, "notes", 7)?;
    let tx = Write::begin(&mut db)?;
    assert_eq!(next(&tx, &NoteWriter), 8);
    assert_eq!(next(&tx, &NoteWriter), 9);
    assert_eq!(next(&tx, &PinWriter), 1);
    tx.commit()?;
    let tx = Write::begin(&mut db)?;
    assert_eq!(next(&tx, &NoteWriter), 10);
    Ok(())
}
