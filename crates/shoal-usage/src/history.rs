use anyhow::Result;
use rusqlite::Connection;
use serde::Deserialize;
use shoal_ids::space_ids::SpaceId;
use shoal_store::log::{self, EntryClass, Query, Sequence};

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
        let query = Query {
            space: Some(space.clone()),
            class: Some(EntryClass::Usage),
            ..Query::after(after, PAGE)
        };
        let entries = log::entries(db, &query)?;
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

#[cfg(test)]
mod tests;
