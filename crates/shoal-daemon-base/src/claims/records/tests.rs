use super::*;

/// The states of claims, one of each kind.
pub(super) fn states() -> Vec<StoredState> {
    (ClaimKind::ALL.iter())
        .map(|&kind| StoredState {
            kind,
            daemon_run: "run".into(),
        })
        .collect()
}
