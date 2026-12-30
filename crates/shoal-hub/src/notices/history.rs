use std::collections::BTreeMap;

use super::provisional::Provisional;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::notices::{Heard, NoticeId, ThreadChange};
use shoal_store::{Key, State, Write, kinds::Index};

shoal_store::stored_record! {
    pub(crate) HistoryKind(NoticeHistory) kind hub_notice_history {
        const INDEXES: &'static [Index<NoticeHistory>] = &[INHERITED, BY_ORDER];

        fn key(entry: &NoticeHistory) -> Key {
            entry.channel.key()
        }
    }
    schema = crate::SCHEMA;
    writer = HistoryWriter;
    samples = samples();
}

const INHERITED: Index<NoticeHistory> = Index {
    name: "inherited",
    key: |row| matches!(row.channel, Channel::Inherited(..)).then(|| Key::new("pending")),
};

const BY_ORDER: Index<NoticeHistory> = Index {
    name: "by_order",
    key: |row| {
        matches!(row.channel, Channel::Reserved(..)).then(|| Key::new(row.number.to_string()))
    },
};

pub(super) fn pending(state: &State) -> impl Iterator<Item = &NoticeHistory> {
    state.find::<HistoryKind>(&INHERITED, &Key::new("pending"))
}

pub(super) fn reservations(state: &State, order: u64) -> impl Iterator<Item = &NoticeHistory> {
    state.find::<HistoryKind>(&BY_ORDER, &Key::new(order.to_string()))
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Channel {
    Issued,
    Accepted(MemberId),
    Applied(SpaceId),
    Restored(SpaceId),
    Authored(SpaceId),
    Completed(SpaceId),
    Undone(SpaceId),
    TakenOver(SpaceId, MemberId),
    Diverged(SpaceId, MemberId, Vec<(u64, u64)>),
    Reserved(SpaceId, NoticeId),
    Inherited(SpaceId, Vec<NoticeId>),
    Provisional(SpaceId, Provisional),
    /// What the source of an imported space had heard of the parties of its
    /// threads, until its restore.
    Carried(SpaceId, BTreeMap<SpaceId, Heard>),
}

impl Channel {
    pub(super) fn key(&self) -> Key {
        match self {
            Self::Issued => Key::new("issued"),
            Self::Accepted(member) => Key::new(format!("accepted/{member}")),
            Self::Applied(space) => Key::new(format!("applied/{space}")),
            Self::Restored(space) => Key::new(format!("restored/{space}")),
            Self::Authored(space) => Key::new(format!("authored/{space}")),
            Self::Completed(space) => Key::new(format!("completed/{space}")),
            Self::Undone(space) => Key::new(format!("undone/{space}")),
            Self::Diverged(space, member, _) => Key::new(format!("diverged/{space}/{member}")),
            Self::TakenOver(space, member) => Key::new(format!("taken_over/{space}/{member}")),
            Self::Reserved(space, id) => {
                Key::new(format!("reserved/{space}/{}/{}", id.sender, id.number))
            }
            Self::Inherited(space, _) => Key::new(format!("inherited/{space}")),
            Self::Provisional(space, _) => Key::new(format!("provisional/{space}")),
            Self::Carried(space, _) => Key::new(format!("carried/{space}")),
        }
    }

    pub(super) fn last(&self, state: &State) -> u64 {
        state
            .get::<HistoryKind>(&self.key())
            .map_or(0, |entry| entry.number)
    }
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct NoticeHistory {
    pub(crate) channel: Channel,
    pub(crate) number: u64,
}

pub(crate) struct Receipts {
    pub(crate) applied: u64,
    pub(crate) restored: u64,
}

impl Receipts {
    pub(super) fn read(state: &State, opener: &SpaceId) -> Self {
        Self {
            applied: Channel::Applied(opener.clone()).last(state),
            restored: Channel::Restored(opener.clone()).last(state),
        }
    }

    pub(crate) fn take(
        self,
        opener: &SpaceId,
        number: u64,
        change: ThreadChange,
    ) -> Option<NoticeHistory> {
        let latest = self.applied.max(self.restored);
        let (channel, last) = match change {
            ThreadChange::Completed | ThreadChange::Undone => {
                (Channel::Applied(opener.clone()), self.applied)
            }
            ThreadChange::Removed { .. } => (Channel::Applied(opener.clone()), latest),
            ThreadChange::Restored => (Channel::Restored(opener.clone()), latest),
        };
        accept(channel, last, number)
    }
}

pub(crate) fn next_number(last: u64) -> anyhow::Result<u64> {
    last.checked_add(1)
        .ok_or_else(|| anyhow::anyhow!("the notice sequence is exhausted"))
}

pub(crate) fn issue(tx: &Write<'_>) -> anyhow::Result<u64> {
    let channel = Channel::Issued;
    let number = next_number(channel.last(&tx.state()))?;
    tx.put(&HistoryWriter::new(), NoticeHistory { channel, number });
    Ok(number)
}

pub(super) fn advance(tx: &Write<'_>, channel: Channel, number: u64) {
    let last = channel.last(&tx.state());
    if let Some(entry) = accept(channel, last, number) {
        save(tx, entry);
    }
}

pub(super) fn save(tx: &Write<'_>, entry: NoticeHistory) {
    tx.put(&HistoryWriter::new(), entry);
}

pub(crate) fn accept(channel: Channel, last: u64, number: u64) -> Option<NoticeHistory> {
    (number > last).then_some(NoticeHistory { channel, number })
}

#[cfg(test)]
fn carried_sample() -> BTreeMap<SpaceId, Heard> {
    use shoal_protocol::hub::notices::PartyState;
    let states = [
        PartyState::Working,
        PartyState::Finished,
        PartyState::Removed { finished: true },
    ];
    (states.into_iter().zip(1..))
        .map(|(state, through)| {
            let party = SpaceId::from(format!("party-{through}"));
            (party, Heard { through, state })
        })
        .collect()
}

#[cfg(test)]
fn samples() -> Vec<NoticeHistory> {
    let member = MemberId::from("desk".to_owned());
    let id = NoticeId {
        sender: member.clone(),
        number: 1,
    };
    [
        Channel::Issued,
        Channel::TakenOver(SpaceId::from("chat"), member.clone()),
        Channel::Diverged(SpaceId::from("chat"), member.clone(), vec![(1, 2)]),
        Channel::Accepted(member),
        Channel::Applied(SpaceId::from("desk")),
        Channel::Restored(SpaceId::from("desk")),
        Channel::Authored(SpaceId::from("desk")),
        Channel::Completed(SpaceId::from("desk")),
        Channel::Undone(SpaceId::from("desk")),
        Channel::Reserved(SpaceId::from("desk"), id.clone()),
        Channel::Inherited(SpaceId::from("desk"), vec![id]),
        Channel::Provisional(
            SpaceId::from("desk"),
            Provisional {
                restored: 2,
                ..Default::default()
            },
        ),
        Channel::Provisional(
            SpaceId::from("completed"),
            Provisional {
                applied: 2,
                restored: 1,
                completion: Some(shoal_protocol::hub::notices::CompletionNotice::Completed(2)),
            },
        ),
        Channel::Carried(SpaceId::from("moved"), carried_sample()),
        Channel::Provisional(
            SpaceId::from("undone"),
            Provisional {
                applied: 2,
                restored: 0,
                completion: Some(shoal_protocol::hub::notices::CompletionNotice::Undone(2)),
            },
        ),
    ]
    .into_iter()
    .map(|channel| NoticeHistory { channel, number: 2 })
    .collect()
}
