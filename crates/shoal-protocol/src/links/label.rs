//! Changes to a repository's own labels, and what each did.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Proposed;
use crate::forge::conventions::labels::{
    Label,
    change::{LabelEdit, NewLabel},
    deletion::DeletionPlan,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeletionStep {
    /// Read what deleting the label named `name` removes, for the caller to
    /// confirm, or propose the deletion where it needs approval.
    Plan { name: String },
    /// Delete the label while it and its uses are as `plan` read them.
    Confirm { plan: DeletionPlan },
}

impl DeletionStep {
    /// The name of the label the step deletes.
    pub fn name(&self) -> &str {
        match self {
            Self::Plan { name } => name,
            Self::Confirm { plan } => &plan.label.label.name,
        }
    }
}

/// The deletion that waits for the caller's confirmation, the label Shoal
/// deleted, or the proposal that waits for approval instead.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum LabelDeletion {
    Planned(PlannedDeletion),
    Deleted(PlannedDeletion),
    Proposed(Proposed),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlannedDeletion {
    /// The URL of the repository whose label the plan deletes.
    pub repository: String,
    pub plan: DeletionPlan,
}
