use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use serde_json::{Value, json};
use shoal_store::Key;
use shoal_store::schema::Sources;

/// The hold each review places on the threads of its findings, on behalf
/// of the workspace it reviews, while that workspace exists. A forward
/// moves a finding to another holder but leaves its review, so the
/// review's record names the workspace.
pub(super) fn derive(sources: &Sources<'_>) -> Result<Vec<(Key, Value)>> {
    let spaces: BTreeSet<String> = (sources.records("spaces")?.into_iter())
        .filter_map(|space| Some(space["id"].as_str()?.to_owned()))
        .collect();
    let workspaces: BTreeMap<i64, String> = (sources.records("reviews")?.into_iter())
        .filter_map(|review| {
            Some((
                review["id"].as_i64()?,
                review["workspace_id"].as_str()?.to_owned(),
            ))
        })
        .collect();
    let mut derived = Vec::new();
    for thread in sources.records("thread_states")? {
        let (Some(id), Some(review)) = (thread["id"].as_i64(), thread["review_id"].as_i64()) else {
            continue;
        };
        let Some(workspace) = workspaces.get(&review) else {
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

#[cfg(test)]
mod tests;
