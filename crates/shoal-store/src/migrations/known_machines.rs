//! The preparation of migration 349. The tree a joined machine keeps of the
//! hub's spaces names each machine with its number, which it learns at the
//! next directory it reads; until then the number is unknown, 0.
use anyhow::{Context as _, Result};
use rusqlite::{Connection, OptionalExtension as _};
use serde_json::{Value, json};

pub(super) fn number_machines(db: &Connection) -> Result<()> {
    let tree: Option<String> = db
        .query_row("SELECT tree FROM hub_known_tree WHERE id=1", [], |row| {
            row.get(0)
        })
        .optional()?;
    let Some(tree) = tree else {
        return Ok(());
    };
    let mut tree: Value = serde_json::from_str(&tree).context("the kept tree is no JSON")?;
    let machines = (tree.get_mut("machines"))
        .and_then(Value::as_array_mut)
        .context("the kept tree lists no machines")?;
    for machine in machines.iter_mut() {
        let [id, name] = machine
            .as_array()
            .and_then(|pair| <[Value; 2]>::try_from(pair.clone()).ok())
            .context("a kept machine is no pair of its ID and name")?;
        *machine = json!({"id": id, "number": 0, "name": name});
    }
    db.execute(
        "UPDATE hub_known_tree SET tree=?1 WHERE id=1",
        [tree.to_string()],
    )?;
    Ok(())
}
