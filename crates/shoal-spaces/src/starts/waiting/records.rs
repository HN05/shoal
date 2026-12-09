//! What a waiting preparation's row keeps as JSON: the steps it runs once
//! it starts, the environment it runs them in and what it waits for.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::forge::items::reference::ItemInput;
use crate::model::PreparationWait;
use crate::protocol::operations::{Preparation, QueuedLaunch};

shoal_store::stored_record! {
    /// The steps of a waiting preparation, as its row keeps them.
    pub(super) StepsRecord(StoredSteps) in waiting_preparations.steps;
    schema = crate::SCHEMA;
    samples = tests::steps();
}

shoal_store::stored_record! {
    /// The environment a waiting preparation runs its steps in.
    pub(super) EnvRecord(BTreeMap<String, String>) in waiting_preparations.env;
    schema = crate::SCHEMA;
    samples = vec![[("CI".to_owned(), "1".to_owned())].into(), BTreeMap::new()];
}

shoal_store::stored_record! {
    /// What a preparation waits for, as its row keeps it.
    pub(crate) WaitRecord(StoredWait) in waiting_preparations.waits;
    schema = crate::SCHEMA;
    samples = tests::waits();
}

/// What a preparation waits for.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "for", rename_all = "snake_case")]
pub(crate) enum StoredWait {
    Blockers { blocked_by: Vec<String> },
    Base { space: String },
    Disk,
    Stopped,
}

impl From<PreparationWait> for StoredWait {
    fn from(waits: PreparationWait) -> Self {
        match waits {
            PreparationWait::Blockers { blocked_by } => Self::Blockers { blocked_by },
            PreparationWait::Base { space } => Self::Base { space },
            PreparationWait::Disk => Self::Disk,
            PreparationWait::Stopped => Self::Stopped,
        }
    }
}

impl From<StoredWait> for PreparationWait {
    fn from(waits: StoredWait) -> Self {
        match waits {
            StoredWait::Blockers { blocked_by } => Self::Blockers { blocked_by },
            StoredWait::Base { space } => Self::Base { space },
            StoredWait::Disk => Self::Disk,
            StoredWait::Stopped => Self::Stopped,
        }
    }
}

/// The steps of a waiting preparation.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredSteps {
    setup: bool,
    post_setup: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pr: Option<ItemInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent: Option<Box<QueuedLaunch>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    waiting: Option<Box<QueuedLaunch>>,
}

impl From<Preparation> for StoredSteps {
    fn from(steps: Preparation) -> Self {
        let Preparation {
            setup,
            post_setup,
            pr,
            agent,
            waiting,
        } = steps;
        Self {
            setup,
            post_setup,
            pr,
            agent,
            waiting,
        }
    }
}

impl From<StoredSteps> for Preparation {
    fn from(steps: StoredSteps) -> Self {
        let StoredSteps {
            setup,
            post_setup,
            pr,
            agent,
            waiting,
        } = steps;
        Self {
            setup,
            post_setup,
            pr,
            agent,
            waiting,
        }
    }
}

#[cfg(test)]
mod tests;
