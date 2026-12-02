//! Each alert's place in the order this machine recorded alerts in, which
//! lists and follows go by, apart from its number, which a hub may give
//! again. A place is never given twice, whatever alerts go.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::Write;
use shoal_store::records::Json;

shoal_store::stored_record! {
    /// The last place an alert here took.
    SequenceRecord(Sequence) in alert_sequence.record;
    schema = crate::SCHEMA;
    samples = tests::sequences();
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
struct Sequence {
    last: i64,
}

/// Take the place after the last an alert here took, for a new alert.
pub(super) fn next(tx: &Write<'_>) -> Result<i64> {
    let stored = tx.query_row("SELECT record FROM alert_sequence", [], |row| {
        row.get::<_, Json<SequenceRecord>>(0)
    })?;
    let taken = Sequence {
        last: stored.into_inner().last + 1,
    };
    tx.execute(
        "UPDATE alert_sequence SET record=?1",
        [Json::<SequenceRecord>::new(taken)],
    )?;
    Ok(taken.last)
}

#[cfg(test)]
mod tests;
