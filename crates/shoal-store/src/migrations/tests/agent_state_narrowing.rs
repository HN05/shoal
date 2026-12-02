//! Migration 410: a turn state's start, prompt cache and interrupt move to
//! the agents schema's agent_states.
use super::*;

#[test]
fn a_turn_state_s_record_moves_to_the_agents_schema() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 409)?;
    db.execute_batch(
        r#"INSERT INTO spaces(id,name) VALUES ('work','work');
         INSERT INTO space_agent_state(space_id,state,record)
             VALUES ('work','idle','{"since":5,"interrupted":true}');"#,
    )?;

    migrate_to(&mut db, 410)?;

    let state: String = db.query_row(
        "SELECT state FROM space_agent_state WHERE space_id='work'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(state, "idle");
    let record: String = db.query_row(
        "SELECT record FROM agent_states WHERE space_id='work'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(record, r#"{"since":5,"interrupted":true}"#);
    Ok(())
}
