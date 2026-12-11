use shoal_protocol::time::UnixTime;

use super::*;

/// Each revert of [`crate::revert::tests::samples`] on a repository of its
/// own, in a state its record fits, the last one claimed.
pub(super) fn operations() -> Vec<LinkOperationRecord> {
    let states = ["asking", "creating", "finishing", "removing"];
    let reverts = crate::revert::tests::samples().into_iter().zip(states);
    let mut operations: Vec<_> = (reverts.enumerate())
        .map(|(n, (record, state))| {
            let subject = RepositoryId::from(format!("repo-{n}"));
            let id = i64::try_from(n).expect("few samples") + 1;
            let begun = UnixTime::from_seconds(1_796_480_476);
            let kind = LinkOperationKind::Revert;
            StoredOperation::new(
                id,
                subject,
                kind,
                state,
                LinkOperation::Revert(record),
                begun,
            )
        })
        .collect();
    let last = operations.pop().expect("samples");
    operations.push(last.claimed_by(7));
    operations
}
