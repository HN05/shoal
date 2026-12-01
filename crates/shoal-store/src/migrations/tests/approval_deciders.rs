//! Migration 385: a request the user decides names space 0 as its decider.
use super::*;
use shoal_ids::space_ids::SpaceId;

#[test]
fn a_request_the_user_decides_names_space_0() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 384)?;
    db.execute_batch(
        "INSERT INTO spaces(id,name) VALUES ('work','work'),('lead','lead');
         INSERT INTO access_requests(id,space_id,target_key,name,status,decider,record,
                 space_number,number)
             VALUES ('user','work','pool','default','pending',NULL,'{}',1,1),
                 ('lead','work','pool','other','pending','lead','{}',1,2);",
    )?;

    migrate_to(&mut db, 385)?;

    let deciders = db
        .prepare("SELECT id,decider FROM access_requests ORDER BY id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    assert_eq!(
        deciders,
        [
            ("lead".to_owned(), "lead".to_owned()),
            ("user".to_owned(), SpaceId::ROOT.to_owned()),
        ]
    );
    Ok(())
}
