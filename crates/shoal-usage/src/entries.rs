use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{
    Write,
    log::{self, Change, NewEntry, Sequence},
};
use shoal_time::UnixTime;

use crate::record::Usage;

/// A record to append, at the time its log entry takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub at: UnixTime,
    pub usage: Usage,
}

/// Append each of `made`, a record of the space `space`, in `tx`, and
/// return their sequence numbers.
pub fn append(tx: &Write<'_>, space: &SpaceId, made: &[Made]) -> Result<Vec<Sequence>> {
    (made.iter())
        .map(|made| {
            let entry = NewEntry {
                at: made.at,
                space: Some(space),
                thread: None,
                change: Change::Usage(&made.usage),
            };
            log::append(tx, &entry)
        })
        .collect()
}

#[cfg(test)]
mod tests;
