//! Migration 349: a joined machine's kept tree names each machine with its
//! number.
use super::*;

#[test]
fn each_kept_machine_takes_an_unknown_number() -> Result<()> {
    let mut db = at_floor()?;
    db.execute(
        "INSERT INTO hub_known_tree(id, tree) VALUES (1, ?1)",
        [r#"{"machine":"desk","machines":[["laptop","Laptop"]],"spaces":[]}"#],
    )?;
    migrate(&mut db)?;
    let tree: String = db.query_row("SELECT tree FROM hub_known_tree", [], |row| row.get(0))?;
    let tree: serde_json::Value = serde_json::from_str(&tree)?;
    assert_eq!(
        tree["machines"],
        serde_json::json!([{"id": "laptop", "number": 0, "name": "Laptop"}])
    );
    Ok(())
}
