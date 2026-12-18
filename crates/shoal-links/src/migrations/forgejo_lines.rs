use anyhow::{Result, bail};
use rmpv::Value;

/// The fields a Forgejo review's entry fingerprints, in the sorted order
/// shoal-forge's read takes them.
const REVIEW_FIELDS: [&str; 4] = ["body", "dismissed", "stale", "state"];

/// Have the snapshot `record` fingerprint each Forgejo review without the
/// reply count and update time, which the line comments its reads now
/// record take over, and read those line comments first as seen.
pub(super) fn read_line_comments(record: &mut Value) -> Result<()> {
    let Value::Map(fields) = record else {
        bail!("a snapshot is no map");
    };
    let Some((_, Value::Map(comments))) =
        (fields.iter_mut()).find(|(name, _)| name.as_str() == Some("comments"))
    else {
        return Ok(());
    };
    let mut rewritten = false;
    for (key, entry) in comments {
        let review = key.as_str().is_some_and(|key| key.starts_with("reviews:"));
        if review && let Some(fingerprint) = review_fingerprint(entry) {
            *fingerprint = Value::from(rewrite(fingerprint.as_str().unwrap_or_default())?);
            rewritten = true;
        }
    }
    if rewritten {
        let unread = Value::Array(vec![Value::from("inline")]);
        fields.push((Value::from("unread_sources"), unread));
    }
    Ok(())
}

/// The fingerprint of the Forgejo review `entry`, the only one that holds
/// a `comments_count`.
fn review_fingerprint(entry: &mut Value) -> Option<&mut Value> {
    let Value::Map(fields) = entry else {
        return None;
    };
    let (_, fingerprint) =
        (fields.iter_mut()).find(|(name, _)| name.as_str() == Some("fingerprint"))?;
    let read: serde_json::Value = serde_json::from_str(fingerprint.as_str()?).ok()?;
    read.get("comments_count").is_some().then_some(fingerprint)
}

/// The Forgejo review fingerprint `old` as the review's read now takes it.
fn rewrite(old: &str) -> Result<String> {
    let old: serde_json::Value = serde_json::from_str(old)?;
    let fields: serde_json::Map<String, serde_json::Value> = (REVIEW_FIELDS.iter())
        .map(|field| ((*field).to_owned(), old[*field].clone()))
        .collect();
    Ok(serde_json::Value::from(fields).to_string())
}

#[cfg(test)]
mod tests;
