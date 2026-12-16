use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    pub(crate) CursorKind(Cursor) kind hub_notice_cursors {
        fn key(cursor: &Cursor) -> Key {
            cursor.channel.key()
        }
    }
    schema = crate::SCHEMA;
    writer = CursorWriter;
    samples = samples();
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Channel {
    Issued,
    Accepted(MemberId),
    Applied(SpaceId),
}

impl Channel {
    fn key(&self) -> Key {
        match self {
            Self::Issued => Key::new("issued"),
            Self::Accepted(member) => Key::new(format!("accepted/{member}")),
            Self::Applied(space) => Key::new(format!("applied/{space}")),
        }
    }

    pub(super) fn last(&self, state: &State) -> u64 {
        state
            .get::<CursorKind>(&self.key())
            .map_or(0, |cursor| cursor.number)
    }
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Cursor {
    channel: Channel,
    pub(crate) number: u64,
}

pub(super) fn issue(tx: &Write<'_>) -> anyhow::Result<u64> {
    let channel = Channel::Issued;
    let number = channel
        .last(&tx.state())
        .checked_add(1)
        .ok_or_else(|| anyhow::anyhow!("the notice sequence is exhausted"))?;
    tx.put(&CursorWriter::new(), Cursor { channel, number });
    Ok(number)
}

pub(crate) fn advance(tx: &Write<'_>, channel: Channel, number: u64) -> bool {
    let last = channel.last(&tx.state());
    let Some(cursor) = accept(channel, last, number) else {
        return false;
    };
    save(tx, cursor);
    true
}

pub(super) fn save(tx: &Write<'_>, cursor: Cursor) {
    tx.put(&CursorWriter::new(), cursor);
}

pub(crate) fn accept(channel: Channel, last: u64, number: u64) -> Option<Cursor> {
    (number > last).then_some(Cursor { channel, number })
}

#[cfg(test)]
fn samples() -> Vec<Cursor> {
    let member = MemberId::from("desk".to_owned());
    [
        Channel::Issued,
        Channel::Accepted(member),
        Channel::Applied(SpaceId::from("desk")),
    ]
    .into_iter()
    .map(|channel| Cursor { channel, number: 2 })
    .collect()
}
