//! Each alert's place in the order this machine recorded alerts in, which
//! lists and follows go by, apart from its number, which a hub may give
//! again. A place is never given twice, whatever alerts go. The store
//! numbers the alerts of a machine in no hub from the same record.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    /// The last place an alert here took, and the highest number one took.
    pub(crate) SequenceKind(Sequence) kind alert_sequence {
        fn key(_: &Sequence) -> Key {
            Key::new(LAST)
        }
    }
    schema = crate::SCHEMA;
    writer = SequenceWriter;
    samples = tests::sequences();
}

/// The key of the one record of [`SequenceKind`].
const LAST: &str = "last";

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Sequence {
    last: i64,
    /// The highest number an alert here took, withdrawn or not.
    highest: i64,
}

/// The record, none before the first alert.
fn sequence(state: &State) -> Sequence {
    state
        .get::<SequenceKind>(&Key::new(LAST))
        .copied()
        .unwrap_or_default()
}

/// Take the place after the last an alert here took, for a new alert
/// numbered `number`, or by the store without one: above every number an
/// alert here took. Returns its number and its place.
pub(super) fn next(tx: &Write<'_>, number: Option<i64>) -> (i64, i64) {
    let Sequence { last, highest } = sequence(&tx.state());
    let held = (super::record::records(&tx.state()).iter())
        .map(|kept| kept.id)
        .max()
        .unwrap_or(0);
    let id = number.unwrap_or(highest.max(held) + 1);
    let taken = Sequence {
        last: last + 1,
        highest: highest.max(id),
    };
    tx.put(&SequenceWriter::new(), taken);
    (id, taken.last)
}

/// The highest number an alert here took, withdrawn or not.
pub(crate) fn highest(state: &State) -> i64 {
    sequence(state).highest
}

#[cfg(test)]
mod tests;
