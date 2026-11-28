use serde_json::Value;

use super::GitHub;
use crate::{conventions::Conventions, items::item::text};

impl Conventions for GitHub {
    /// GitHub keeps its own spelling of a label added in another case.
    fn label_names_fold_case(&self) -> bool {
        true
    }

    /// GitHub's issue edits take a milestone's number.
    fn milestone(&self, listed: &Value) -> Option<(String, u64)> {
        Some((text(&listed["title"])?, listed["number"].as_u64()?))
    }
}
