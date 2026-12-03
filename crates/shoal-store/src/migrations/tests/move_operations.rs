//! Migration 432: each recorded move as an operation, which the spaces it
//! takes name.
use super::*;

#[test]
fn a_recorded_move_becomes_an_operation_that_the_spaces_it_takes_name() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 431)?;
    db.execute_batch(
        r#"INSERT INTO spaces(id,record) VALUES ('top','{}'),('below','{}');
         INSERT INTO space_moves(space_id,destination,destination_kind,ticket,carrying,unsaved,
                 phase,checkpoints,saved_before,created_at,held_until)
             VALUES ('top','{"host":"far","resume":true}','ssh','t','"subtree"','"all"',
                 'delivering','{}','{"below":["run"]}',7,NULL);
         INSERT INTO moving_spaces(space_id,move_id) VALUES ('top','top'),('below','top');"#,
    )?;

    migrate(&mut db)?;

    let (subject, kind, state, record, created): (String, String, String, String, i64) = db
        .query_row(
            "SELECT subject,kind,state,record,created_at FROM space_operations",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )?;
    assert_eq!(
        (subject.as_str(), kind.as_str(), state.as_str(), created),
        ("top", "move", "delivering", 7)
    );
    let record: serde_json::Value = serde_json::from_str(&record)?;
    assert_eq!(
        record,
        serde_json::json!({
            "destination": {"kind": "ssh", "host": "far", "resume": true},
            "ticket": "t", "carrying": "subtree", "unsaved": "all",
            "saved_before": {"below": ["run"]},
        })
    );
    let taken: Vec<String> = db
        .prepare(
            "SELECT moving_spaces.space_id FROM moving_spaces
                JOIN space_operations ON space_operations.id=moving_spaces.operation_id
                ORDER BY moving_spaces.space_id",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    assert_eq!(taken, ["below", "top"]);
    Ok(())
}
