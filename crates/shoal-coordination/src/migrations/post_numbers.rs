use std::collections::HashMap;

use anyhow::{Context, Result};
use serde_json::Value;
use shoal_store::Key;
use shoal_store::schema::Sources;

/// The posts' IDs are in the order they were posted in.
pub(super) fn derive(sources: &Sources<'_>) -> Result<Vec<(Key, Value)>> {
    let id = |post: &Value| post["id"].as_i64().context("a post has no ID");
    let mut counts: HashMap<i64, u32> = HashMap::new();
    let mut derived = Vec::new();
    for mut post in sources.records("thread_posts")? {
        let thread = post["thread_id"].as_i64().context("a post has no thread")?;
        let number = counts.entry(thread).or_default();
        *number += 1;
        post["number"] = (*number).into();
        derived.push((crate::ids::key(id(&post)?), post));
    }
    Ok(derived)
}

#[cfg(test)]
mod tests;
