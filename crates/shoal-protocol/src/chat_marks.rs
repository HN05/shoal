use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{alerts::Recipient, item_numbers::ItemNumber};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatMark {
    Post { thread: ItemNumber },
    Alert { to: MarkedRecipients },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MarkedRecipients {
    User,
    Coordinator {
        space: Recipient,
    },
    /// The coordinator on another machine.
    Above,
    Space {
        space: Recipient,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<String>,
    },
    All {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repository: Option<String>,
    },
}

impl MarkedRecipients {
    pub fn describe(&self) -> String {
        match self {
            Self::User => "the user".into(),
            Self::Coordinator { space }
            | Self::Space {
                space,
                machine: None,
            } => format!("the agent of {}", space.label()),
            Self::Space {
                space,
                machine: Some(machine),
            } => format!("the agent of {} on {machine}", space.label()),
            Self::Above => "the coordinating agent on another machine".into(),
            Self::All { repository: None } => "every agent your scope reaches".into(),
            Self::All {
                repository: Some(repository),
            } => format!("every agent of {repository} your scope reaches"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChatMarked {
    pub mark: ChatMark,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced: Option<ChatMark>,
}
