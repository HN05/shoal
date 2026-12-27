use rmpv::Value;

/// How many parts a stored CI job's key has with its labels: its workflow,
/// name and labels.
const WITH_LABELS: usize = 3;

/// Whether the `run_usage` record holds a CI job's runs under a key without
/// labels.
pub(super) fn lacks_labels(record: &Value) -> bool {
    record["kind"].as_str() == Some("ci_job")
        && (record["key"].as_array()).is_none_or(|key| key.len() < WITH_LABELS)
}

#[cfg(test)]
mod tests;
