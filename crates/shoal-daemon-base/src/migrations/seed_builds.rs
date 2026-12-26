use anyhow::Result;
use rusqlite::Connection;
use serde_json::Value;
use shoal_store::kinds::{kept_moved, remove_moved};

const RUNS: &str = "run_usage";

pub(super) fn forget_repository_seed_builds(db: &Connection) -> Result<()> {
    for (key, runs) in kept_moved::<Value>(db, RUNS)? {
        if runs.get("kind").and_then(Value::as_str) == Some("seed_build") {
            remove_moved(db, RUNS, &key, None)?;
        }
    }
    Ok(())
}
