use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{item_numbers::ItemNumber, threads::Thread};

use crate::threads::{LocatedThread, ThreadLocation};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum EditThread {
    Local(i64),
    Remote(RemoteThread),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct RemoteThread {
    pub space_id: SpaceId,
    pub id: i64,
    pub number: ItemNumber,
}

impl EditThread {
    pub fn of(read: &LocatedThread) -> Self {
        match read.location {
            ThreadLocation::Here => Self::Local(read.thread.id),
            ThreadLocation::Elsewhere => Self::Remote(RemoteThread::of(&read.thread)),
        }
    }

    pub fn local(&self) -> Option<i64> {
        match self {
            Self::Local(id) => Some(*id),
            Self::Remote(_) => None,
        }
    }
}

impl RemoteThread {
    fn of(thread: &Thread) -> Self {
        Self {
            space_id: thread.space_id.clone(),
            id: thread.id,
            number: thread.canonical(),
        }
    }

    #[cfg(test)]
    pub fn sample() -> Self {
        Self {
            space_id: "worker".into(),
            id: 1,
            number: ItemNumber {
                space: 90.into(),
                item: 1,
            },
        }
    }
}

pub(crate) enum EditCheck {
    Local,
    Open(RemoteThread),
    Stale(RemoteThread),
    Unavailable,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Assignment {
    Assign(EditThread),
    Clear,
    Skip,
}

impl EditCheck {
    pub fn assignment(self, selected: Option<EditThread>) -> Assignment {
        match (self, selected) {
            (Self::Local, Some(local @ EditThread::Local(_))) => Assignment::Assign(local),
            (Self::Open(checked), Some(EditThread::Remote(current))) if checked == current => {
                Assignment::Assign(EditThread::Remote(current))
            }
            (Self::Stale(checked), Some(EditThread::Remote(current))) if checked == current => {
                Assignment::Clear
            }
            _ => Assignment::Skip,
        }
    }
}

#[cfg(test)]
mod tests;
