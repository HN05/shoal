//! Changes to a repository's own labels, and what each did.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Proposed;
use crate::forge::conventions::labels::{
    Label,
    change::{LabelEdit, NewLabel},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LabelChange {
    Create(NewLabel),
    /// Edit the label named `name` now.
    Edit {
        name: String,
        edit: LabelEdit,
    },
}

/// The label as the forge has it after the change, or the proposal that
/// waits for approval instead.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum LabelOutcome {
    Proposed(Proposed),
    Changed(Changed),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Changed {
    pub label: Label,
}
