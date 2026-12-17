use shoal_protocol::time::UnixTime;

use super::*;

/// Each revert of [`crate::revert::tests::samples`] and each PR opening of
/// [`crate::pull_opening::tests::samples`] on a repository of its own, in a
/// state its record fits, the last revert claimed.
pub(super) fn operations() -> Vec<LinkOperationRecord> {
    let states = ["asking", "creating", "finishing", "removing"];
    let reverts = crate::revert::tests::samples().into_iter().zip(states);
    let reverts = reverts.map(|(record, state)| (state, LinkOperation::Revert(record)));
    let states = [
        "pushing", "pushing", "opening", "opening", "opening", "opening",
    ];
    let openings = crate::pull_opening::tests::samples()
        .into_iter()
        .zip(states);
    let openings = openings.map(|(record, state)| (state, LinkOperation::PullOpening(record)));
    (reverts.chain(openings).enumerate())
        .map(|(n, (state, record))| {
            let subject = RepositoryId::from(format!("repo-{n}"));
            let id = i64::try_from(n).expect("few samples") + 1;
            let begun = UnixTime::from_seconds(1_796_480_476);
            let operation = StoredOperation::new(id, subject, record.kind(), state, record, begun);
            match n {
                3 => operation.claimed_by(7),
                _ => operation,
            }
        })
        .collect()
}
