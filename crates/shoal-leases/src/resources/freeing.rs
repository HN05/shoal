use std::collections::BTreeMap;

use super::usage::{PoolUsage, select_member};
use super::{Definition, ResourceLease, ResourceRequest};

/// Readers share a member's slot and a writer needs all of them gone, so a
/// member's leases may free a request together where none would alone.
pub(super) fn freeing(
    definition: &Definition,
    request: &ResourceRequest,
    active: &[ResourceLease],
) -> Vec<Vec<ResourceLease>> {
    let grants = |released: &[&ResourceLease]| grants(definition, request, active, released);
    let singles: Vec<&ResourceLease> = (active.iter()).filter(|lease| grants(&[lease])).collect();
    let mut members: BTreeMap<&str, Vec<&ResourceLease>> = BTreeMap::new();
    for lease in active {
        members.entry(&lease.resource).or_default().push(lease);
    }
    let shared = (members.into_values()).filter(|leases| {
        leases.len() > 1
            && leases
                .iter()
                .all(|lease| !singles.iter().any(|single| single.id == lease.id))
            && grants(leases)
    });
    (singles.iter().map(|lease| vec![*lease]))
        .chain(shared)
        .map(|released| released.into_iter().cloned().collect())
        .collect()
}

fn grants(
    definition: &Definition,
    request: &ResourceRequest,
    active: &[ResourceLease],
    released: &[&ResourceLease],
) -> bool {
    let left: PoolUsage<'_> = (active.iter())
        .filter(|lease| released.iter().all(|gone| gone.id != lease.id))
        .collect();
    let available = definition.capacity.saturating_sub(left.slots);
    matches!(
        select_member(definition, request, &left, available),
        Ok(Some(_))
    )
}

#[cfg(test)]
mod tests;
