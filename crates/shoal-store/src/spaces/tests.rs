use anyhow::Result;

use super::*;
use crate::test_support::{migrated, seeds, write};

#[test]
fn a_done_space_is_done_and_its_neighbour_unfinished() -> Result<()> {
    let mut db = migrated()?;
    let done = seeds::ready_workspace(&db, "repo", "topic", "topic")?;
    let open = seeds::ready_workspace(&db, "repo", "other", "other")?;
    seeds::done(&db, &done.id)?;
    let tx = write(&mut db)?;
    assert_eq!(work(&tx, &done.id)?, Work::Done);
    assert_eq!(work(&tx, &open.id)?, Work::Unfinished);
    Ok(())
}
