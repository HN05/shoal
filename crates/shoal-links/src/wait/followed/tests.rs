use serde_json::json;
use shoal_forge::updates::Snapshot;
use shoal_forge_types::updates::SnapshotState;
use shoal_refs::CommitId;

use super::{Follower, awaits_activity, conflict_reported, merged_at, watches_unfinished_run};
use crate::wait::background::save_observation;
use shoal_forge_types::items::link::LinkKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    links::pr::{Registration, RegistrationKind},
    model::Relation,
    time::UnixTime,
};
use shoal_store::Write;
use shoal_store::kinds::Kind as _;
use shoal_store::space_records::SpaceKind;

const PR: &str = "https://forge.example/team/repo/pulls/1";
const HEAD: &str = "1111111111111111111111111111111111111111";

fn conflicting(state: SnapshotState) -> Snapshot {
    let record = json!({"kind": "pr", "comments": {}, "checks": {}, "errors": {},
        "head": HEAD, "conflict": true, "conflict_at": {"head": HEAD, "base": "base"},
        "reported_conflict": {"head": HEAD, "base": "base"}});
    serde_json::from_value::<Snapshot>(record)
        .unwrap()
        .with_state(Some(state))
}

async fn reported(reads: Vec<(&'static str, Snapshot)>) -> bool {
    reported_as(PR, reads).await
}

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

fn run(state: SnapshotState) -> Snapshot {
    let record = json!({"comments": {}, "checks": {}, "conflict": null, "errors": {}});
    serde_json::from_value::<Snapshot>(record)
        .unwrap()
        .with_state(Some(state))
}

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
async fn a_space_awaits_activity_while_it_has_an_unfinished_run() {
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
            let state = tx.state();
            Ok([
                awaits_activity(&state, &"waiting".into())?,
                awaits_activity(&state, &"idle".into())?,
            ])
        })
        .await
        .unwrap();
    assert_eq!(awaiting, [true, false]);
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
fn background_polls_stop_after_completion_and_both_records_show_the_merge() {
    let open = conflicting(SnapshotState::Open);
    let merged = conflicting(SnapshotState::Merged);
    let background = Follower::Background;
    assert!(background.looks_up(Some(&merged), Some(&merged), false));
    assert!(background.looks_up(Some(&merged), Some(&open), true));
    assert!(background.looks_up(Some(&open), Some(&merged), true));
    assert!(!background.looks_up(Some(&merged), Some(&merged), true));
}

#[test]
fn a_watch_keeps_reading_a_merged_pr_until_the_space_is_done() {
    let merged = conflicting(SnapshotState::Merged);
    assert!(Follower::Watch.looks_up(Some(&merged), None, false));
    assert!(!Follower::Watch.looks_up(Some(&merged), None, true));
    assert!(Follower::Watch.looks_up(None, Some(&merged), true));
}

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

#[tokio::test]
async fn each_record_of_an_open_pr_wakes_its_spaces_watch() {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let id = SpaceId::from("watching");
    let seeded = id.clone();
    (store.write(move |tx| shoal_store::test_support::seeds::bare_space(tx, &seeded)))
        .await
        .unwrap();
    let mut watch = store.watch_records(super::open_pr_interests());
    type Edit = fn(&Write<'_>, &SpaceId) -> anyhow::Result<()>;
    let edits: [Edit; 3] = [
        |tx, id| crate::pr::record::put_json(tx, id, json!({"urls": [PR]})),
        |tx, id| {
            let link = (Relation::Related, LinkKind::Pr, PR);
            crate::records::items::record(tx, id, link, None, UnixTime::now())?;
            Ok(())
        },
        |tx, id| save_observation(tx, id, PR, &Snapshot::default()),
    ];
    let space = (SpaceKind::NAME, shoal_store::Key::new("watching"));
    for edit in edits {
        let id = id.clone();
        store.write(move |tx| edit(tx, &id)).await.unwrap();
        let changes = shoal_store::watches::Changes::Keys([space.clone()].into());
        assert_eq!(watch.drain(), Some(changes));
    }
}
