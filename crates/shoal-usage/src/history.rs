use anyhow::Result;
use rusqlite::Connection;
use serde::Deserialize;
use shoal_ids::space_ids::SpaceId;
use shoal_store::log::{self, Entry, EntryClass, Query, Sequence};

use crate::{record::Usage, turns::Recorded};

/// How many entries one read of the log takes.
const PAGE: u32 = 1_000;

/// The part of a usage record that names its response.
#[derive(Deserialize)]
struct Responded {
    #[serde(default)]
    response: Option<String>,
}

/// The IDs of the responses whose usage the space `space` recorded.
pub(crate) fn responses(db: &Connection, space: &SpaceId) -> Result<Vec<String>> {
    let mut responses = Vec::new();
    let mut after = Sequence::START;
    loop {
        let entries = log::entries(db, &usage_after(space, after))?;
        let read = entries.len();
        for entry in entries {
            after = entry.header.sequence;
            let Some(body) = entry.body else { continue };
            responses.extend(body.decode::<Responded>()?.response);
        }
        if read < PAGE as usize {
            return Ok(responses);
        }
    }
}

/// The newest [`PAGE`] usage records of the space `space`, oldest first.
pub(crate) fn newest(db: &Connection, space: &SpaceId) -> Result<Vec<Recorded>> {
    let query = Query {
        space: Some(space.clone()),
        class: Some(EntryClass::Usage),
        ..Query::newest(PAGE)
    };
    let mut records = recorded(log::entries(db, &query)?)?;
    records.reverse();
    Ok(records)
}

/// The usage records of the space `space` after `after` and through
/// `through`, oldest first.
pub(crate) fn between(
    db: &Connection,
    space: &SpaceId,
    mut after: Sequence,
    through: Sequence,
) -> Result<Vec<Recorded>> {
    let mut records = Vec::new();
    loop {
        let query = Query {
            before: Some(Sequence::new(through.get().saturating_add(1))),
            ..usage_after(space, after)
        };
        let entries = log::entries(db, &query)?;
        let read = entries.len();
        after = entries.last().map_or(after, |entry| entry.header.sequence);
        records.extend(recorded(entries)?);
        if read < PAGE as usize {
            return Ok(records);
        }
    }
}

/// A page of the usage entries of the space `space` after `after`.
fn usage_after(space: &SpaceId, after: Sequence) -> Query {
    Query {
        space: Some(space.clone()),
        class: Some(EntryClass::Usage),
        ..Query::after(after, PAGE)
    }
}

/// The records `entries` hold.
fn recorded(entries: Vec<Entry>) -> Result<Vec<Recorded>> {
    (entries.into_iter())
        .filter_map(|entry| {
            let body = entry.body?;
            let header = entry.header;
            Some(body.decode::<Usage>().map(|usage| Recorded {
                sequence: header.sequence,
                at: header.at,
                usage,
            }))
        })
        .collect()
}

#[cfg(test)]
mod tests;
