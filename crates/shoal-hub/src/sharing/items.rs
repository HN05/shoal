use std::collections::BTreeSet;

use shoal_protocol::hub::sharing;

use super::{Agreed, Copy, Edit, Items, Kind};

pub(super) fn edits<S: Kind>(items: &Items<S>, agreed: &Agreed<S>, knows: bool) -> Vec<Edit<S>> {
    let keys: BTreeSet<&S::Key> = items.keys().chain(agreed.keys()).collect();
    (keys.into_iter())
        .filter_map(|key| {
            let value = items.get(key);
            let edited = match agreed.get(key) {
                Some(agreed) => agreed.value.as_ref() != value,
                None => knows && value.is_some(),
            };
            edited.then(|| sharing::Edit {
                key: key.clone(),
                value: value.cloned(),
            })
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Taking {
    Stale,
    Agree,
    /// The kind may keep the value it replaces, since it holds an edit the
    /// hub never got.
    Write {
        keep: bool,
    },
}

pub(crate) fn stale<S: Kind>(copy: &Copy<S>, agreed: Option<&Copy<S>>) -> bool {
    agreed.is_some_and(|agreed| agreed.revision >= copy.revision)
}

pub(crate) fn taking<S: Kind>(
    copy: &Copy<S>,
    item: Option<&S::Value>,
    agreed: Option<&Copy<S>>,
    sent: Option<&Edit<S>>,
) -> Taking {
    if stale::<S>(copy, agreed) {
        return Taking::Stale;
    }
    // An item edited again since it was sent keeps that edit for the next
    // round to send.
    if item == copy.value.as_ref() || sent.is_some_and(|sent| sent.value == copy.value) {
        return Taking::Agree;
    }
    let edited = match agreed {
        Some(agreed) => agreed.value.as_ref() != item,
        None => item.is_some(),
    };
    Taking::Write {
        keep: edited && item.is_some(),
    }
}

#[cfg(test)]
mod tests;
