use shoal_store::{
    Key, State,
    kinds::Kind,
    watches::{Interest, Route},
};

use super::{
    numbering::{self, NumberingKind, UnconfirmedKind},
    receipts::{self, ReceiptKind},
    record::KeptKind,
};

pub fn interests() -> [Interest; 4] {
    [
        Interest::all::<KeptKind>(),
        Interest::all::<ReceiptKind>(),
        Interest::all::<UnconfirmedKind>(),
        Interest::all::<Spares>(),
    ]
}

struct Spares;

impl Route for Spares {
    type Source = NumberingKind;
    type Target = NumberingKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        (numbering::spare_pool(before) != numbering::spare_pool(after))
            .then(|| key.clone())
            .into_iter()
            .collect()
    }
}

pub enum Change {
    Alert(i64),
    Confirmation(i64),
    Spares,
}

pub fn change(kind: &str, key: &Key) -> Option<Change> {
    match kind {
        KeptKind::NAME => Some(Change::Alert(key.as_str().parse().expect("alert number"))),
        ReceiptKind::NAME => Some(Change::Alert(
            receipts::alert_of(key).expect("alert number"),
        )),
        UnconfirmedKind::NAME => Some(Change::Confirmation(
            key.as_str().parse().expect("alert number"),
        )),
        NumberingKind::NAME => Some(Change::Spares),
        _ => None,
    }
}

pub fn awaits_confirmation(state: &State, id: i64) -> bool {
    state
        .get::<UnconfirmedKind>(&Key::new(id.to_string()))
        .is_some()
}
