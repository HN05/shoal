//! The link records of a space: each item it links, with what the daemon
//! last observed of the item on its forge.
use shoal_forge::updates::Snapshot;
use shoal_protocol::subscriptions::records::{Check, Link, LookupError};
use shoal_store::State;

use crate::model::{Relation, Space};

/// Each item `space` links, with what the daemon last observed of it on
/// its forge, as `state` records it.
pub(super) fn space_links(state: &State, space: &Space) -> Vec<Link> {
    let links = &space.links;
    let assigned = (links.issues.iter().chain(&links.prs)).map(|item| {
        (
            Relation::Assigned,
            item.kind(),
            &item.url,
            item.title.clone(),
        )
    });
    let recorded = [
        (Relation::Opened, &links.opened),
        (Relation::Related, &links.related),
    ]
    .into_iter()
    .flat_map(|(relation, items)| {
        items
            .iter()
            .map(move |item| (relation, item.kind(), &item.url, item.title.clone()))
    });
    assigned
        .chain(recorded)
        .map(|(relation, kind, url, title)| {
            let observed = shoal_links::wait::followed::observed_item(state, &space.id, url.url());
            let observed = observed.as_ref();
            Link {
                id: format!("{}/{relation}/{url}", space.id),
                space_id: space.id.clone(),
                kind,
                url: url.clone(),
                relation,
                title,
                state: observed.and_then(Snapshot::state),
                head: observed.and_then(Snapshot::head).cloned(),
                checks: observed.map_or_else(Vec::new, checks),
                conflict: observed.and_then(Snapshot::head_conflict),
                lookup_errors: observed.map_or_else(Vec::new, lookup_errors),
            }
        })
        .collect()
}

/// The CI checks of a PR's head, as the daemon last observed them.
fn checks(observed: &Snapshot) -> Vec<Check> {
    observed
        .head_checks()
        .map(|check| Check {
            name: check.name,
            state: check.result,
            complete: check.result.complete(),
        })
        .collect()
}

/// What the daemon could not read of an item when it last looked.
fn lookup_errors(observed: &Snapshot) -> Vec<LookupError> {
    observed
        .errors()
        .map(|(source, message)| LookupError {
            source: source.into(),
            message: message.into(),
        })
        .collect()
}
