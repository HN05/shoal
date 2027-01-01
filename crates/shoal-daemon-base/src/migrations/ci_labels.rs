use rmpv::Value;

const WITH_LABELS: usize = 3;

pub(super) fn lacks_labels(record: &Value) -> bool {
    record["kind"].as_str() == Some("ci_job")
        && (record["key"].as_array()).is_none_or(|key| key.len() < WITH_LABELS)
}

#[cfg(test)]
mod tests;
