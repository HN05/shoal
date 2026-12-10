use serde_json::json;
use shoal_forge::updates::Snapshot;
use shoal_forge_types::updates::SnapshotState;
use shoal_refs::CommitId;

use super::{
    Follower, awaiting_activity, awaits_activity, conflict_reported, merged_at,
    watches_unfinished_run,
};
use crate::wait::background::save_observation;
use shoal_forge_types::items::link::LinkKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    links::pr::{Registration, RegistrationKind},
    model::Relation,
    time::UnixTime,
};
use shoal_store::Write;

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
    reported_as(PR, reads).await
}

/// [`reported`], asking for the PR as `asked`.
async fn reported_as(asked: &'static str, reads: Vec<(&'static str, Snapshot)>) -> bool {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    store
        .write(move |tx| {
            for (space, read) in &reads {
                shoal_store::test_support::seeds::bare_space(tx, &(*space).into())?;
                save_observation(tx, &(*space).into(), PR, read)?;
            }
            Ok(conflict_reported(
                &tx.state(),
                &asked.parse()?,
                &CommitId::from(HEAD),
            ))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn an_open_prs_reported_conflict_counts_at_its_head() {
    assert!(reported(vec![("open", conflicting(SnapshotState::Open))]).await);
}

#[tokio::test]
async fn a_report_counts_for_the_pr_by_another_forges_route() {
    // The poll read the PR by `/pulls/`; a GitHub Enterprise PR, asked for by
    // a run whose link reads as another forge, differs only by its route.
    let asked = "https://forge.example/team/repo/pull/1";
    assert!(reported_as(asked, vec![("open", conflicting(SnapshotState::Open))]).await);
    let other = "https://forge.example/team/repo/pull/2";
    assert!(!reported_as(other, vec![("open", conflicting(SnapshotState::Open))]).await);
}

#[tokio::test]
async fn the_last_report_of_a_poll_that_saw_the_pr_close_no_longer_counts() {
    let reads = vec![("closed", conflicting(SnapshotState::Closed))];
    assert!(!reported(reads).await);
}

const RUN: &str = "https://forge.example/team/repo/actions/runs/7";

/// A poll's read of the run in `state`.
fn run(state: SnapshotState) -> Snapshot {
    let record = json!({"comments": {}, "checks": {}, "conflict": null, "errors": {}});
    serde_json::from_value::<Snapshot>(record)
        .unwrap()
        .with_state(Some(state))
}

/// Whether a space that links `RUN`, when `linked`, as the poll last read
/// it, if it did, watches an unfinished run.
async fn unfinished(linked: bool, read: Option<Snapshot>) -> bool {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    store
        .write(move |tx| {
            let space = "space".into();
            shoal_store::test_support::seeds::bare_space(tx, &space)?;
            if linked {
                related_run(tx, &space)?;
            }
            if let Some(read) = &read {
                save_observation(tx, &space, RUN, read)?;
            }
            watches_unfinished_run(&tx.state(), &space)
        })
        .await
        .unwrap()
}

/// Record [`RUN`] as related to the space `id`.
fn related_run(tx: &Write<'_>, id: &SpaceId) -> anyhow::Result<()> {
    let item = (Relation::Related, LinkKind::Ci, RUN);
    crate::records::items::record(tx, id, item, None, UnixTime::now())?;
    Ok(())
}

#[tokio::test]
async fn a_space_without_runs_watches_no_unfinished_run() {
    assert!(!unfinished(false, None).await);
}

#[tokio::test]
async fn a_run_no_poll_read_yet_is_unfinished() {
    assert!(unfinished(true, None).await);
}

#[tokio::test]
async fn a_running_run_is_unfinished() {
    assert!(unfinished(true, Some(run(SnapshotState::Running))).await);
}

#[tokio::test]
async fn a_failed_run_is_finished() {
    assert!(!unfinished(true, Some(run(SnapshotState::Failed))).await);
}

#[tokio::test]
async fn the_spaces_awaiting_activity_are_those_with_an_unfinished_run() {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let awaiting = store
        .write(move |tx| {
            for space in ["waiting", "idle"] {
                shoal_store::test_support::seeds::bare_space(tx, &space.into())?;
            }
            related_run(tx, &"waiting".into())?;
            awaiting_activity(&tx.state())
        })
        .await
        .unwrap();
    assert_eq!(awaiting, ["waiting".into()].into());
}

#[tokio::test]
async fn a_space_awaits_a_merge_lookup_that_found_no_run_yet() {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let (before, after) = store
        .write(move |tx| {
            let space = "merged".into();
            shoal_store::test_support::seeds::bare_space(tx, &space)?;
            let before = awaits_activity(&tx.state(), &space)?;
            let merged = crate::wait::merge_lookups::Merged::Push("origin".into());
            let commit = CommitId::from(HEAD);
            let branch = "main".parse()?;
            crate::wait::merge_lookups::start_lookup(
                tx,
                &space,
                &merged,
                &commit,
                &branch,
                shoal_protocol::time::UnixTime::now(),
            );
            Ok((before, awaits_activity(&tx.state(), &space)?))
        })
        .await
        .unwrap();
    assert!(!before && after);
}

#[test]
fn the_background_poll_looks_up_a_merge_until_the_cursor_and_baseline_record_it() {
    let (open, merged) = (
        conflicting(SnapshotState::Open),
        conflicting(SnapshotState::Merged),
    );
    let background = Follower::Background;
    // The watch saw the merge first, so the baseline has yet to log it.
    assert!(background.looks_up(Some(&merged), Some(&open), false));
    // A pending delivery kept the cursor from taking the merge.
    assert!(background.looks_up(Some(&open), Some(&merged), false));
    assert!(!background.looks_up(Some(&merged), Some(&merged), false));
}

#[test]
fn a_watch_stops_looking_up_a_merge_its_cursor_recorded() {
    let merged = conflicting(SnapshotState::Merged);
    // An explicit watch follows an item no baseline records.
    assert!(!Follower::Watch.looks_up(Some(&merged), None, false));
    assert!(Follower::Watch.looks_up(None, Some(&merged), false));
}

/// Whether a space that assigns [`PR`], as the poll last read it in
/// `state`, merged the PR at `head`.
async fn merged_at_head(state: SnapshotState, head: &'static str) -> bool {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    store
        .write(move |tx| {
            let space = "space".into();
            shoal_store::test_support::seeds::bare_space(tx, &space)?;
            // An assigned PR is linked through its watch.
            let registration = Registration {
                kind: RegistrationKind::Watch {
                    urls: vec![PR.parse()?],
                    merged_head: None,
                },
                error: None,
            };
            crate::pr::store_registration(tx, &space, Some(&registration));
            save_observation(tx, &space, PR, &conflicting(state))?;
            merged_at(&tx.state(), &space, &CommitId::from(head))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn an_assigned_pr_merged_at_the_head_merged_it() {
    assert!(merged_at_head(SnapshotState::Merged, HEAD).await);
}

#[tokio::test]
async fn an_assigned_pr_merged_at_another_head_did_not_merge_this_one() {
    let other = "2222222222222222222222222222222222222222";
    assert!(!merged_at_head(SnapshotState::Merged, other).await);
}

#[tokio::test]
async fn an_open_assigned_pr_merged_nothing() {
    assert!(!merged_at_head(SnapshotState::Open, HEAD).await);
}
