use shoal_protocol::time::UnixTime;

use super::*;
use crate::moves::intent::tests::states;
use crate::removal::tests::workspace_paths;

/// A move for each set of states its workspaces return to, and a removal
/// for each set of workspace paths, with and without the checkout's
/// identity.
pub(crate) fn samples() -> Vec<RepositoryOperation> {
    let removals = (workspace_paths().into_iter().enumerate()).map(|(n, workspace_paths)| {
        RepositoryOperation::Removal(RemovalRecord {
            directory_id: (n == 0).then(|| "1:2".to_owned()),
            workspace_paths,
            unattended: n == 0,
        })
    });
    let moves = (states().into_iter().enumerate()).map(|(n, states)| {
        RepositoryOperation::Move(MoveRecord {
            source: format!("/repo-{n}").into(),
            destination: format!("/moved-{n}").into(),
            source_id: "1:2".to_owned(),
            destination_id: "1:3".to_owned(),
            states,
        })
    });
    moves.chain(removals).collect()
}

/// Each operation of [`samples`] on a repository of its own, in each state
/// its kind has, the last one claimed.
pub(super) fn operations() -> Vec<RepositoryOperationRecord> {
    let states = [
        "moving",
        "switched",
        "rolling_back",
        "moving",
        "removing_spaces",
        "deleting_files",
    ];
    let mut operations: Vec<_> = (samples().into_iter().zip(states).enumerate())
        .map(|(n, (record, state))| {
            let kind = record.kind();
            let subject = RepositoryId::from(format!("repo-{n}"));
            let id = i64::try_from(n).expect("few samples") + 1;
            let begun = UnixTime::from_seconds(1_796_480_476);
            StoredOperation::new(id, subject, kind, state, record, begun)
        })
        .collect();
    let last = operations.pop().expect("samples");
    operations.push(last.claimed_by(7));
    operations
}
