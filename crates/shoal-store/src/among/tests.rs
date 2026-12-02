use anyhow::Result;

use super::*;
use crate::test_support::{migrated, seeds};

#[test]
fn the_condition_names_only_the_spaces_bound() -> Result<()> {
    let db = migrated()?;
    let ids = ["first", "second", "third"].map(SpaceId::from);
    for id in &ids {
        seeds::bare_space(&db, id)?;
    }
    let among = Among::new([&ids[0], &ids[2]]);
    let sql = format!(
        "SELECT id FROM spaces WHERE {} ORDER BY id",
        Among::condition("id")
    );
    let found: Vec<SpaceId> = db
        .prepare(&sql)?
        .query_map([among], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    assert_eq!(found, [ids[0].clone(), ids[2].clone()]);
    Ok(())
}
