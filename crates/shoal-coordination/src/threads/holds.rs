//! The holds that keep a thread whatever its holders, as
//! `docs/design/coordination.md` states under Thread lifetime.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::reviews::ReviewId;
use shoal_protocol::subscriptions::changes::Affected;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use super::stored::{ThreadStateKind, affected_by_thread};
use crate::ids;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A hold on a thread. It goes with the thread, and with the review
    /// that holds it, which goes with its workspace's record.
    pub(crate) ThreadHoldKind(StoredThreadHold) kind thread_holds {
        const REFERENCES: &'static [Reference<StoredThreadHold>] = &[
            Reference::kind::<ThreadStateKind>(
                "thread",
                |hold| Some(ids::key(hold.thread_id)),
                OnRemove::Cascade,
            ),
            Reference::kind::<shoal_store::space_records::SpaceKind>(
                "space",
                |hold| hold.keeper.reviewed().map(|space| Key::new(space.as_str())),
                OnRemove::Cascade,
            ),
        ];
        const INDEXES: &'static [Index<StoredThreadHold>] = &[HOLDS_BY_THREAD];

        fn key(hold: &StoredThreadHold) -> Key {
            hold_key(hold.thread_id, &hold.keeper)
        }

        fn affects(state: &State, hold: &StoredThreadHold) -> Vec<Affected> {
            affected_by_thread(state, hold.thread_id)
        }
    }
    schema = crate::SCHEMA;
    writer = ThreadHoldWriter;
    samples = tests::records();
}

const HOLDS_BY_THREAD: Index<StoredThreadHold> = Index {
    name: "by_thread",
    key: |hold| Some(ids::key(hold.thread_id)),
};

/// The key of the hold `keeper` places on the thread `thread`.
fn hold_key(thread: i64, keeper: &Keeper) -> Key {
    let keeper = match keeper {
        Keeper::User => "user".to_owned(),
        Keeper::Space { space_id } | Keeper::Elsewhere { space_id } => {
            format!("space:{space_id}")
        }
        Keeper::Review { review_id, .. } => format!("review:{review_id}"),
    };
    Key::of(&[&thread.to_string(), &keeper])
}

/// What holds a thread: the user, a space of this machine or another, or
/// a review of a workspace, which holds the threads of its findings while
/// it exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "by", rename_all = "snake_case")]
pub(crate) enum Keeper {
    User,
    Space {
        space_id: SpaceId,
    },
    /// A space of another machine, which keeps the space's record, so the
    /// hold stays until it is released or the thread goes.
    Elsewhere {
        space_id: SpaceId,
    },
    Review {
        review_id: ReviewId,
        workspace_id: SpaceId,
    },
}

impl Keeper {
    /// The party `party` stands for, space 0 for the user.
    pub(crate) fn party(state: &State, party: &SpaceId) -> Self {
        let space_id = party.clone();
        if party.is_root() {
            Self::User
        } else if shoal_store::spaces::exists(state, party) {
            Self::Space { space_id }
        } else {
            Self::Elsewhere { space_id }
        }
    }

    /// The workspace of the review that holds the thread.
    fn reviewed(&self) -> Option<&SpaceId> {
        match self {
            Self::Review { workspace_id, .. } => Some(workspace_id),
            Self::User | Self::Space { .. } | Self::Elsewhere { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredThreadHold {
    pub(crate) thread_id: i64,
    pub(crate) keeper: Keeper,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) reason: Option<String>,
    pub(crate) created_at: UnixTime,
}

/// Place `keeper`'s hold on the thread `thread`, or give the one it has
/// the reason `reason`.
pub(crate) fn place(tx: &Write<'_>, thread: i64, keeper: Keeper, reason: Option<String>) {
    let created_at = (tx.state().get::<ThreadHoldKind>(&hold_key(thread, &keeper)))
        .map_or_else(UnixTime::now, |placed| placed.created_at);
    let hold = StoredThreadHold {
        thread_id: thread,
        keeper,
        reason,
        created_at,
    };
    tx.put(&ThreadHoldWriter::new(), hold);
}

/// Release `keeper`'s hold on the thread `thread`; whether it had one.
pub(crate) fn release(tx: &Write<'_>, thread: i64, keeper: &Keeper) -> bool {
    tx.remove(&ThreadHoldWriter::new(), &hold_key(thread, keeper))
}

/// The holds on the thread `thread`, oldest first.
pub(crate) fn of_thread(state: &State, thread: i64) -> Vec<&StoredThreadHold> {
    let mut holds: Vec<&StoredThreadHold> = state
        .find::<ThreadHoldKind>(&HOLDS_BY_THREAD, &ids::key(thread))
        .collect();
    holds.sort_by_key(|hold| hold.created_at);
    holds
}

/// Release the holds the space `id` placed, once this machine forgets the
/// space. A removal keeps them, so a restore brings them back.
pub(crate) fn forget_space(tx: &Write<'_>, id: &SpaceId) {
    let placed = Keeper::Space {
        space_id: id.clone(),
    };
    let held: Vec<i64> = (tx.state().all::<ThreadHoldKind>())
        .filter(|hold| hold.keeper == placed)
        .map(|hold| hold.thread_id)
        .collect();
    for thread in held {
        release(tx, thread, &placed);
    }
}

#[cfg(test)]
mod tests;
