use std::ops::Deref;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

// `ForgeRepo::job_labels` spells them as the forge matches them.
/// Sorted, each once.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(from = "Vec<String>")]
#[schemars(inline, with = "Vec<String>")]
pub struct JobLabels(Vec<String>);

impl From<Vec<String>> for JobLabels {
    fn from(mut labels: Vec<String>) -> Self {
        labels.sort_unstable();
        labels.dedup();
        Self(labels)
    }
}

impl FromIterator<String> for JobLabels {
    fn from_iter<I: IntoIterator<Item = String>>(labels: I) -> Self {
        Vec::from_iter(labels).into()
    }
}

impl Deref for JobLabels {
    type Target = [String];

    fn deref(&self) -> &[String] {
        &self.0
    }
}

#[cfg(test)]
mod tests;
