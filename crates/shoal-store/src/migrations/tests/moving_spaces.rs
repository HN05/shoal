//! Migration 367: the spaces each recorded move takes, in their own table.
use super::*;

#[test]
fn a_recorded_move_takes_its_space_and_those_it_saved_work_of() -> Result<()> {
    let mut db = at_floor()?;
    db.execute_batch(
        "INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
         BEGIN;
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
             VALUES ('top','/top','top','ready','abc','/admin'),
                 ('below','/below','below','ready','abc','/admin');
         INSERT INTO spaces(id,kind,repository_id,name)
             VALUES ('top','workspace','repo','top'),('below','workspace','repo','below');
         COMMIT;
         INSERT INTO space_moves(space_id,destination,ticket,carrying,unsaved,phase,
                 saved_before,created_at)
             VALUES ('top','{\"kind\":\"file\",\"path\":\"/p\"}','t','\"subtree\"','\"all\"',
                 'packing','{\"below\":[\"run\"],\"gone\":[]}',1);",
    )?;

    migrate_to(&mut db, 367)?;

    let mut reading = db.prepare("SELECT space_id,move_id FROM moving_spaces ORDER BY space_id")?;
    let moving = reading
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    assert_eq!(
        moving,
        [("below".into(), "top".into()), ("top".into(), "top".into())]
    );
    Ok(())
}
