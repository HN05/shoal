use std::collections::BTreeMap;

use anyhow::Result;
use serde_json::{Value, json};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Key;
use shoal_store::schema::Sources;

/// The user holds the worktrees that a space they held kept.
pub(super) fn derive(sources: &Sources<'_>) -> Result<Vec<(Key, Value)>> {
    let mut reasons: BTreeMap<String, Value> = BTreeMap::new();
    for hold in sources.records("space_holds")? {
        let (Some("user"), Some(space)) = (hold["placed_by"].as_str(), hold["space_id"].as_str())
        else {
            continue;
        };
        let reason = hold.get("reason").unwrap_or(&hold["name"]).clone();
        reasons.entry(space.to_owned()).or_insert(reason);
    }
    let accesses = sources.records("worktree_accesses")?;
    let mut derived: BTreeMap<Key, Value> = BTreeMap::new();
    for access in &accesses {
        let (Some(space), Some(worktree)) =
            (access["space_id"].as_str(), access["worktree_id"].as_str())
        else {
            continue;
        };
        let keeps = access["access"] == "write" || access.get("hold").is_some();
        let Some(reason) = reasons.get(space).filter(|_| keeps) else {
            continue;
        };
        let users = (accesses.iter())
            .find(|own| own["space_id"] == SpaceId::ROOT && own["worktree_id"] == worktree);
        if users.is_some_and(|own| own.get("hold").is_some()) {
            continue;
        }
        let level = users.map_or(json!("read"), |own| own["access"].clone());
        let key = Key::of(&[SpaceId::ROOT, worktree]);
        derived.entry(key).or_insert_with(|| {
            json!({
                "space_id": SpaceId::ROOT,
                "worktree_id": worktree,
                "access": level,
                "hold": { "reason": reason },
            })
        });
    }
    Ok(derived.into_iter().collect())
}
