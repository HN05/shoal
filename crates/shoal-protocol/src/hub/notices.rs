use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};

use super::routing::Told;
use crate::threads::CloseCause;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NoticeSequence {
    pub issued: u64,
    pub completion: Option<CompletionNotice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CompletionNotice {
    Completed(u64),
    Undone(u64),
}

impl CompletionNotice {
    pub fn number(self) -> u64 {
        match self {
            Self::Completed(number) | Self::Undone(number) => number,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NoticeId {
    pub sender: MemberId,
    pub number: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Notice {
    Event {
        told: Told,
        fallback: Fallback,
    },
    Threads {
        opener: SpaceId,
        change: ThreadChange,
    },
    PassOnMoved {
        moved: SpaceId,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Fallback {
    Log,
    User,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ThreadChange {
    Closed(CloseCause),
    Reopened(CloseCause),
}
