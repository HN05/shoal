use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};

use super::routing::Told;
use std::collections::BTreeMap;

pub type Deferred = BTreeMap<SpaceId, Vec<NoticeId>>;
pub type Reservations = BTreeMap<SpaceId, Vec<(NoticeId, u64)>>;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NoticeSequence {
    pub issued: u64,
    pub deferred: Vec<NoticeId>,
    pub completion: Option<CompletionNotice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CompletionNotice {
    Completed(u64),
    Undone(u64),
}

impl CompletionNotice {
    pub fn change(self) -> ThreadChange {
        match self {
            Self::Completed(_) => ThreadChange::Completed,
            Self::Undone(_) => ThreadChange::Undone,
        }
    }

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
        order: Option<u64>,
        change: ThreadChange,
    },
}

/// What becomes of an event its recipient refuses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Fallback {
    Log,
    User,
    HandBack(Box<HandBack>),
    /// What the hub returns to the sender of an event whose recipient
    /// refused a `HandBack`.
    RefusedAnnouncement(Box<HandBack>),
}

/// An approval request's announcement to a decider on another machine,
/// which the request's machine gives back to its user should the decider
/// refuse it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HandBack {
    /// The request's key, which unlike its number never names another
    /// request.
    pub approval: String,
    pub decider: SpaceId,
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
            } if previous.number() < number => Some((previous.number(), previous.change())),
            _ => None,
        };
        prior.into_iter().chain([(number, self)])
    }
}
