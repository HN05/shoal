use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    pub(crate) SequenceKind(Sequence) kind alert_sequence {
        fn key(_: &Sequence) -> Key {
            Key::new(LAST)
        }
    }
    schema = crate::SCHEMA;
    writer = SequenceWriter;
    samples = tests::sequences();
}

const LAST: &str = "last";

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Sequence {
    last: i64,
    highest: i64,
}

fn sequence(state: &State) -> Sequence {
    state
        .get::<SequenceKind>(&Key::new(LAST))
        .copied()
        .unwrap_or_default()
}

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

pub(crate) fn highest(state: &State) -> i64 {
    sequence(state).highest
}

#[cfg(test)]
mod tests;
