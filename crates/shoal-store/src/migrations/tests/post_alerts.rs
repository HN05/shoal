//! Migration 350: the hub's summaries name each post's alert by its number
//! and place.
use super::*;

#[test]
fn a_summarized_post_names_its_alert_at_the_place_of_its_number() -> Result<()> {
    let mut db = at_floor()?;
    db.execute_batch(
        r#"INSERT INTO hub_members(id,kind,name,public_key,joined_at)
            VALUES ('desk','machine','desk','k1',1);
        INSERT INTO hub_spaces(space_id,member_id,summary,reported_at) VALUES ('w1','desk',
            '{"id":"w1","number":4,"threads":[{"posts":[{"id":1,"alert_id":9},
                {"id":2,"ui":{"dataModel":{"alert_id":3}}}]}]}',10);"#,
    )?;
    migrate_until(&mut db, 350)?;
    let summary: String = db.query_row("SELECT summary FROM hub_spaces", [], |row| row.get(0))?;
    let summary: serde_json::Value = serde_json::from_str(&summary)?;
    assert_eq!(
        summary["threads"][0]["posts"],
        serde_json::json!([
            {"id": 1, "alert": {"id": 9, "seq": 9}},
            {"id": 2, "ui": {"dataModel": {"alert_id": 3}}}
        ])
    );
    Ok(())
}
