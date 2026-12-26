//! What a replica asks of a peer that serves it other machines' records,
//! and what the peer delivers, as `docs/design/hub.md` describes under
//! Replicas of other machines.
use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;

use super::{
    changes::{Change, Member},
    cursors::Cursor,
};
use crate::{change_log::Sequence, time::UnixTime};

/// What a replica asks of a source machine's state records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CatchUp {
    /// The changes numbered after the cursor.
    After(Cursor),
    /// Every record of the machine.
    Snapshot(Option<MemberId>),
}

impl CatchUp {
    pub fn machine(&self) -> Option<&MemberId> {
        match self {
            Self::After(cursor) => cursor.machine.as_ref(),
            Self::Snapshot(machine) => machine.as_ref(),
        }
    }
}

/// What a peer sends of a source machine's state records.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    /// Every record of the cursor's machine, as of the cursor.
    Snapshot {
        cursor: Cursor,
        members: Vec<Member>,
    },
    /// The changes of the cursor's machine numbered after `after` and
    /// through the cursor, in the cursor's log.
    Batch {
        after: Sequence,
        cursor: Cursor,
        changes: Vec<Change>,
    },
}

impl Delivery {
    pub fn cursor(&self) -> &Cursor {
        match self {
            Self::Snapshot { cursor, .. } | Self::Batch { cursor, .. } => cursor,
        }
    }
}

/// Whether the peer reaches a source machine, as its listing says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    Online,
    Away { since: UnixTime },
}

/// What a peer sends a replica that follows other machines' records.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RecordNews {
    /// Every source machine the peer serves, in place of the last listing.
    Listing(BTreeMap<MemberId, Reach>),
    Delivery(Delivery),
    /// The answer to a catch-up of a machine whose records the peer keeps
    /// from another release, which this one cannot read. The peer sends a
    /// snapshot once the machine sent it the records anew.
    Unreadable(MemberId),
}
