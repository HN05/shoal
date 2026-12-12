//! Migration 487: the last journal entry retention removed moves into
//! `log_forgotten`.
use super::*;
use crate::log::{EntryClass, Sequence, forgotten};

#[test]
fn the_journal_s_last_removed_entry_moves_into_the_forgotten_classes() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 486)?;
    db.execute("UPDATE journal_pruned SET id=42", [])?;
    migrate(&mut db)?;
    assert_eq!(forgotten(&db, EntryClass::Journal)?, Sequence::new(42));
    Ok(())
}
