use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_store::kinds::Index;
use shoal_store::{Key, State, Write};

use crate::time::UnixTime;
use crate::triggers::state::records::trigger_key;

shoal_store::stored_record! {
    pub(crate) ClockKind(StoredClock) kind trigger_issues {
        const INDEXES: &'static [Index<StoredClock>] = &[BY_TRIGGER, BY_SCOPE];

        fn key(clock: &StoredClock) -> Key {
            clock_key(&clock.scope, &clock.name, &clock.url)
        }
    }
    schema = crate::SCHEMA;
    writer = ClockWriter;
    samples = tests::clocks();
}

const BY_TRIGGER: Index<StoredClock> = Index {
    name: "by_trigger",
    key: |clock| Some(trigger_key(&clock.scope, &clock.name)),
};

const BY_SCOPE: Index<StoredClock> = Index {
    name: "by_scope",
    key: |clock| Some(Key::new(clock.scope.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredClock {
    scope: String,
    name: String,
    url: ItemRef,
    unowned_since: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    held_until: Option<UnixTime>,
}

fn clock_key(scope: &str, name: &str, url: &ItemRef) -> Key {
    Key::of(&[scope, name, url.url()])
}

struct Changes<'a> {
    gone: Vec<&'a ItemRef>,
    new: Vec<&'a ItemRef>,
}

fn changes<'a>(tracked: &'a [Tracked], matched: &'a HashSet<ItemRef>) -> Changes<'a> {
    let gone = (tracked.iter())
        .map(|tracked| &tracked.url)
        .filter(|url| !matched.contains(*url))
        .collect();
    let new = (matched.iter())
        .filter(|url| !tracked.iter().any(|tracked| tracked.url == **url))
        .collect();
    Changes { gone, new }
}

fn in_order(tracked: &mut [Tracked]) {
    tracked.sort_by(|a, b| {
        (a.unowned_since.cmp(&b.unowned_since)).then_with(|| a.url.url().cmp(b.url.url()))
    });
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tracked {
    pub url: ItemRef,
    pub unowned_since: UnixTime,
    pub held_until: Option<UnixTime>,
}

/// A clock that goes starts again once its issue is back. Returns them all.
pub fn track(
    tx: &Write<'_>,
    scope: &str,
    name: &str,
    matched: &HashSet<ItemRef>,
    now: UnixTime,
) -> Vec<Tracked> {
    let kept = tracked(&tx.state(), scope, name);
    let Changes { gone, new } = changes(&kept, matched);
    for url in gone {
        tx.remove(&ClockWriter::new(), &clock_key(scope, name, url));
    }
    for url in new {
        let clock = StoredClock {
            scope: scope.to_owned(),
            name: name.to_owned(),
            url: url.clone(),
            unowned_since: now,
            held_until: None,
        };
        tx.put(&ClockWriter::new(), clock);
    }
    tracked(&tx.state(), scope, name)
}

pub fn tracked(state: &State, scope: &str, name: &str) -> Vec<Tracked> {
    let mut tracked: Vec<Tracked> = (state
        .find::<ClockKind>(&BY_TRIGGER, &trigger_key(scope, name)))
    .map(|clock| Tracked {
        url: clock.url.clone(),
        unowned_since: clock.unowned_since,
        held_until: clock.held_until,
    })
    .collect();
    in_order(&mut tracked);
    tracked
}

/// Forgetting the clocks starts each issue's clock again.
pub fn forget(tx: &Write<'_>, scope: &str, name: &str) {
    let state = tx.state();
    for clock in state.find::<ClockKind>(&BY_TRIGGER, &trigger_key(scope, name)) {
        tx.remove(&ClockWriter::new(), &clock_key(scope, name, &clock.url));
    }
}

pub(crate) fn forget_scope(tx: &Write<'_>, scope: &str) {
    let state = tx.state();
    for clock in state.find::<ClockKind>(&BY_SCOPE, &Key::new(scope)) {
        tx.remove(
            &ClockWriter::new(),
            &clock_key(scope, &clock.name, &clock.url),
        );
    }
}

pub fn hold(tx: &Write<'_>, scope: &str, name: &str, url: &ItemRef, until: UnixTime) {
    let state = tx.state();
    let Some(stored) = state.get::<ClockKind>(&clock_key(scope, name, url)) else {
        return;
    };
    let held = StoredClock {
        held_until: Some(until),
        ..stored.clone()
    };
    tx.put(&ClockWriter::new(), held);
}

#[cfg(test)]
mod tests;
