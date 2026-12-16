use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};

use super::routing::Told;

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
    Completed,
    Undone,
    Removed {
        completion: Option<CompletionNotice>,
    },
    Restored,
}

impl ThreadChange {
    pub fn ordered(self, number: u64) -> impl Iterator<Item = (u64, Self)> {
        let prior = match self {
            Self::Removed {
                completion: Some(previous),
            } if previous.number() < number => {
                let change = match previous {
                    CompletionNotice::Completed(_) => Self::Completed,
                    CompletionNotice::Undone(_) => Self::Undone,
                };
                Some((previous.number(), change))
            }
            _ => None,
        };
        prior.into_iter().chain([(number, self)])
    }
}
