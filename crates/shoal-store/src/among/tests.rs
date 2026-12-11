use anyhow::Result;

use super::*;

#[test]
fn the_condition_names_only_the_spaces_bound() -> Result<()> {
    let db = rusqlite::Connection::open_in_memory()?;
    let ids = ["first", "second", "third"].map(SpaceId::from);
    db.execute("CREATE TABLE spaces(id TEXT)", [])?;
    for id in &ids {
        db.execute("INSERT INTO spaces(id) VALUES (?1)", [id])?;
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
