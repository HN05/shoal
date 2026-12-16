use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{
    Key, Read, State,
    watches::{Interest, Route},
};

use super::{ApprovalRequest, DecisionStatus, RequestKind, Selected, StoredRequest};

fn pending(request: &StoredRequest) -> bool {
    request.status == DecisionStatus::Pending && !request.decider.is_root()
}

struct Pending;

impl Route for Pending {
    type Source = RequestKind;
    type Target = RequestKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let relevant = |state: &State| state.get::<RequestKind>(key).is_some_and(pending);
        (relevant(before) || relevant(after))
            .then(|| key.clone())
            .into_iter()
            .collect()
    }
}

pub fn interest() -> Interest {
    Interest::all::<Pending>()
}

pub fn decided_by(state: &State, space: &SpaceId) -> Vec<Key> {
    Selected::decided_by(state, space)
        .filter(|request| pending(request.0))
        .map(|request| Key::new(request.key()))
}

pub fn requests(read: &Read<'_>, keys: Option<&HashSet<Key>>) -> Result<Vec<ApprovalRequest>> {
    let state = read.state();
    let selected = match keys {
        None => Selected::every(state),
        Some(keys) => Selected {
            requests: keys
                .iter()
                .filter_map(|key| state.get::<RequestKind>(key))
                .collect(),
        },
    };
    selected.filter(|request| pending(request.0)).requests(read)
}
