use serde_json::json;
use shoal_forge::updates::Snapshot;
use shoal_forge_types::updates::SnapshotState;
use shoal_refs::CommitId;

use super::conflict_reported;
use crate::wait::background::save_observation;

const PR: &str = "https://forge.example/team/repo/pulls/1";
const HEAD: &str = "1111111111111111111111111111111111111111";

/// A poll's read of the PR in `state`, with its conflict at `HEAD`
/// reported.
fn conflicting(state: SnapshotState) -> Snapshot {
    let record = json!({"kind": "pr", "comments": {}, "checks": {}, "errors": {},
        "head": HEAD, "conflict": true, "conflict_at": {"head": HEAD, "base": "base"},
        "reported_conflict": {"head": HEAD, "base": "base"}});
    serde_json::from_value::<Snapshot>(record)
        .unwrap()
        .with_state(Some(state))
}

/// Whether the polls of the spaces `reads` names, each with its read of the
/// PR, count the PR's head conflicting.
async fn reported(reads: Vec<(&'static str, Snapshot)>) -> bool {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store(root.path().join("state.db"))
        .await
        .unwrap();
    store
        .write(move |tx| {
            for (space, read) in &reads {
                shoal_store::test_support::seeds::bare_space(tx, &(*space).into())?;
                save_observation(tx, &(*space).into(), PR, read)?;
            }
            conflict_reported(tx, PR, &CommitId::from(HEAD))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn an_open_prs_reported_conflict_counts_at_its_head() {
    assert!(reported(vec![("open", conflicting(SnapshotState::Open))]).await);
}

#[tokio::test]
async fn the_last_report_of_a_poll_that_saw_the_pr_close_no_longer_counts() {
    let reads = vec![("closed", conflicting(SnapshotState::Closed))];
    assert!(!reported(reads).await);
}
