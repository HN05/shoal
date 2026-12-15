use std::collections::HashMap;

use anyhow::{Context, Result};
use serde_json::Value;
use shoal_store::Key;
use shoal_store::schema::Sources;

/// Each review with its number among its workspace's reviews, from 1 in
/// the order of the reviews' IDs, which is the order they began in.
pub(super) fn derive(sources: &Sources<'_>) -> Result<Vec<(Key, Value)>> {
    let id = |review: &Value| review["id"].as_i64().context("a review has no ID");
    let mut reviews = sources.records("reviews")?;
    reviews.sort_by_key(|review| review["id"].as_i64());
    let mut counts: HashMap<String, u32> = HashMap::new();
    let mut derived = Vec::new();
    for mut review in reviews {
        let workspace = (review["workspace_id"].as_str()).context("a review has no workspace")?;
        let number = counts.entry(workspace.to_owned()).or_default();
        *number += 1;
        review["number"] = (*number).into();
        derived.push((Key::new(id(&review)?.to_string()), review));
    }
    Ok(derived)
}

#[cfg(test)]
mod tests;
