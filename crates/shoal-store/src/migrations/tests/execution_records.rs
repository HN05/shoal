//! Migration 401: an execution's scope token and agent execution move to
//! its registration.
use super::*;

#[test]
fn an_execution_s_token_and_agent_execution_move_to_its_registration() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 400)?;
    db.execute_batch(
        "INSERT INTO spaces(id,name) VALUES ('work','work');
         INSERT INTO executions(id,space_id,state,scope_token,agent_execution)
             VALUES ('command','work','running','token','agent'),
                 ('agent','work','running',NULL,NULL);",
    )?;

    migrate_to(&mut db, 401)?;

    let registrations = db
        .prepare("SELECT execution_id,record FROM execution_registrations")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    assert_eq!(
        registrations,
        [(
            "command".to_owned(),
            r#"{"scope_token":"token","agent_execution":"agent"}"#.to_owned()
        )]
    );
    Ok(())
}
