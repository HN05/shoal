use std::collections::BTreeSet;

use anyhow::Result;
use serde_json::{Value, json};
use shoal_store::Key;
use shoal_store::schema::Sources;

/// The hold each review places on the threads of its findings, on behalf
/// of the workspace it reviews: the space that holds the thread, else the
/// one it is numbered in, while that workspace exists.
pub(super) fn derive(sources: &Sources<'_>) -> Result<Vec<(Key, Value)>> {
    let spaces: BTreeSet<String> = (sources.records("spaces")?.into_iter())
        .filter_map(|space| Some(space["id"].as_str()?.to_owned()))
        .collect();
    let mut derived = Vec::new();
    for thread in sources.records("thread_states")? {
        let (Some(id), Some(review)) = (thread["id"].as_i64(), thread["review_id"].as_i64()) else {
            continue;
        };
        let holder = thread["holder_id"]
            .as_str()
            .filter(|holder| !is_root(holder));
        let Some(workspace) = holder.or(thread["space_id"].as_str()) else {
            continue;
        };
        if !spaces.contains(workspace) {
            continue;
        }
        let key = Key::of(&[&id.to_string(), &format!("review:{review}")]);
        let hold = json!({
            "thread_id": id,
            "keeper": { "by": "review", "review_id": review, "workspace_id": workspace },
            "created_at": thread["created_at"],
        });
        derived.push((key, hold));
    }
    Ok(derived)
}

fn is_root(space: &str) -> bool {
    shoal_ids::space_ids::SpaceId::from(space.to_owned()).is_root()
}

#[cfg(test)]
mod tests;
