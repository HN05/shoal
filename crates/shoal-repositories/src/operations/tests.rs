use super::*;
use crate::moves::intent::tests::states;

/// A move for each set of states its workspaces return to.
pub(crate) fn samples() -> Vec<RepositoryOperation> {
    (states().into_iter().enumerate())
        .map(|(n, states)| {
            RepositoryOperation::Move(MoveRecord {
                source: format!("/repo-{n}").into(),
                destination: format!("/moved-{n}").into(),
                source_id: "1:2".to_owned(),
                destination_id: "1:3".to_owned(),
                states,
            })
        })
        .collect()
}
