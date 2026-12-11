//! The record changes a write makes, over the state it began from.
use std::{collections::BTreeSet, sync::Arc};

use crate::kinds::{Key, KindInfo, Stored};
use crate::state::State;

/// A write's records: the state it began from, and that state with its
/// changes made.
pub(crate) struct Overlay {
    pub base: Arc<State>,
    state: State,
    /// Each record a change touched, by kind and key.
    pub touched: BTreeSet<(&'static str, Key)>,
    /// The removed records whose referrers the commit has yet to remove or
    /// refuse.
    pub unsettled: Vec<Removed>,
    /// Each removed record, which a referrer that remains may not name.
    pub removed: Vec<(&'static str, Key)>,
    /// Each lifecycle move its kind does not declare.
    pub undeclared: Vec<String>,
}

/// A record a change removed.
pub(crate) struct Removed {
    pub info: &'static dyn KindInfo,
    pub key: Key,
    pub record: Stored,
}

impl Overlay {
    pub fn new(base: Arc<State>) -> Self {
        Self {
            state: State::clone(&base),
            base,
            touched: BTreeSet::new(),
            unsettled: Vec::new(),
            removed: Vec::new(),
            undeclared: Vec::new(),
        }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn put(&mut self, info: &'static dyn KindInfo, record: Stored) {
        let key = info.key(&record);
        let records = self.state.kind_mut(info);
        if let Some(old) = records.get(&key)
            && let Some(undeclared) = undeclared_move(info, &key, old, &record)
        {
            self.undeclared.push(undeclared);
        }
        records.insert(record);
        self.touched.insert((info.name(), key));
    }

    /// Put `record` whatever state the record it replaces holds.
    #[cfg(any(test, feature = "test-support"))]
    pub fn put_in_any_state(&mut self, info: &'static dyn KindInfo, record: Stored) {
        let key = info.key(&record);
        self.state.kind_mut(info).insert(record);
        self.touched.insert((info.name(), key));
    }

    pub fn remove(&mut self, info: &'static dyn KindInfo, key: &Key) -> bool {
        let Some(record) = self.state.kind_mut(info).remove(key) else {
            return false;
        };
        self.touched.insert((info.name(), key.clone()));
        self.removed.push((info.name(), key.clone()));
        self.unsettled.push(Removed {
            info,
            key: key.clone(),
            record,
        });
        true
    }

    /// The state with the changes made, once the commit has settled them.
    pub fn into_state(self) -> State {
        self.state
    }
}

/// Why `info`'s record `key` may not move from `old` to `new`, when its
/// lifecycle declares no such move.
fn undeclared_move(info: &dyn KindInfo, key: &Key, old: &Stored, new: &Stored) -> Option<String> {
    let (field, moves) = info.moves()?;
    let (from, to) = (info.state(old)?, info.state(new)?);
    if from == to || moves.contains(&(from, to)) {
        return None;
    }
    Some(format!(
        "{} {key}'s {field} never moves from {from} to {to}",
        info.name()
    ))
}
