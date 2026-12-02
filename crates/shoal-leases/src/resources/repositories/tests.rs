use super::*;

/// Checkouts as repository leases' rows keep them.
pub(super) fn checkouts() -> Vec<StoredCheckout> {
    vec![StoredCheckout {
        path: "/checkouts/app".into(),
    }]
}
