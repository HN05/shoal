use serde_json::{Value, json};
use shoal_forge_types::{items::link::LinkKind, updates::SnapshotState};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::Relation;
use shoal_store::test_support::seeds;

use super::*;
use crate::{
    follow_ups::FollowUp,
    head_statuses::PolledHead,
    stand_in::{StandInRecords, alerts::KeptAlerts, service},
    wait::conflict_cancels::Conflict,
};

mod changes;
mod polled;
mod related;
mod synced;

const PR: &str = "https://forge.example/team/repo/pulls/1";

/// A read of the space `fix`, whose coordinator is the agent of `lead`
/// when that space is above it.
fn unsynced<'a>(agents: &'a OwnAgents, records: &'a dyn Records) -> BaselineRead<'a> {
    BaselineRead {
        merges: None,
        agents,
        tracked: TrackedAgents::of(&[lead()]),
        records,
        synced: HashMap::new(),
    }
}

fn alerting() -> StandInRecords {
    StandInRecords {
        alerts: Box::new(KeptAlerts::default()),
        ..StandInRecords::default()
    }
}

/// Records the space `lead` and puts the space `fix` below it.
fn lead_fix(tx: &Write<'_>) -> Result<()> {
    seeds::ready_workspace(tx, "repo", lead().as_str(), "lead")?;
    seeds::parent(tx, &fix(), &lead())
}

/// The messages of the alerts the agent of `lead` keeps about an assigned
/// PR's end.
fn ends_told(state: &shoal_store::State) -> Vec<String> {
    let kept = crate::stand_in::alerts::kept(state, Some(&lead())).into_iter();
    let ends = kept.filter(|(kind, space, _)| {
        *kind == shoal_protocol::alerts::AlertKind::PrEnded && space.as_ref() == Some(&fix())
    });
    ends.map(|(_, _, message)| message).collect()
}

async fn last_read(reads: Vec<Snapshot>) -> FollowUps {
    last_read_of(Relation::Opened, &OwnAgents::default(), reads).await
}

async fn last_read_of(relation: Relation, agents: &OwnAgents, reads: Vec<Snapshot>) -> FollowUps {
    last_read_after(relation, agents, None, reads, ends_told)
        .await
        .0
}

/// What the last of `reads` follows up with, and what `kept` reads of the
/// state once they committed.
async fn last_read_after<T>(
    relation: Relation,
    agents: &OwnAgents,
    linked: Option<Snapshot>,
    reads: Vec<Snapshot>,
    kept: fn(&shoal_store::State) -> T,
) -> (FollowUps, T) {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let links = service(root.path(), store.clone(), "");
    let agents = agents.clone();
    let follow_ups = store.write(move |tx| {
        let id = SpaceId::from("fix");
        seeds::ready_workspace(tx, "repo", id.as_str(), "fix")?;
        lead_fix(tx)?;
        match relation {
            Relation::Assigned => {
                let registration = shoal_protocol::links::pr::Registration {
                    kind: shoal_protocol::links::pr::RegistrationKind::Watch {
                        urls: vec![PR.parse()?],
                        merged_head: None,
                    },
                    error: None,
                };
                crate::pr::store_registration(tx, &id, Some(&registration));
            }
            _ => links.record(tx, &id, relation, LinkKind::Pr, PR, Some("Fix"))?,
        }
        if let Some(linked) = linked {
            start_baseline(tx, &id, PR, &linked)?;
        }
        let (mut follow_ups, records) = (FollowUps::default(), alerting());
        for read in reads {
            let polled = unsynced(&agents, &records);
            follow_ups = record_baseline(tx, &id, vec![(PR.into(), read)], &polled)?;
        }
        Ok(follow_ups)
    });
    let follow_ups = follow_ups.await.unwrap();
    (follow_ups, kept(&store.state()))
}

fn read(fields: Value) -> Snapshot {
    let mut record = json!({"comments": {}, "checks": {}, "conflict": null, "errors": {}});
    record
        .as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    let snapshot: Snapshot = serde_json::from_value(record).unwrap();
    snapshot.with_state(Some(SnapshotState::Open))
}

fn detailed(draft: bool, assignees: &[&str]) -> Snapshot {
    read(json!({"details": {
        "title": "Fix", "body": "", "labels": [], "assignees": assignees, "draft": draft,
    }}))
}

fn at_base(base: char, conflict: bool) -> Snapshot {
    let (head, base) = ("a".repeat(40), base.to_string().repeat(40));
    read(json!({
        "head": head, "base": base, "conflict": conflict,
        "conflict_at": {"head": head, "base": base},
    }))
}

fn fix() -> SpaceId {
    SpaceId::from("fix")
}

fn lead() -> SpaceId {
    SpaceId::from("lead")
}

/// What follows the alert of an assigned PR's end that `lead` takes.
fn lead_alerted() -> FollowUps {
    FollowUps::alerted(shoal_daemon_base::notifications::Alerted {
        wakes: shoal_daemon_base::signals::Wake::Messages.into(),
        user: false,
    })
}

#[tokio::test]
async fn a_merge_the_background_poll_sees_syncs_the_repository() {
    let merged = read(json!({})).with_state(Some(SnapshotState::Merged));
    let follow_ups = last_read(vec![read(json!({})), merged]).await;
    let synced = FollowUp::SyncRepository(RepositoryId::from("repo"));
    assert_eq!(follow_ups, FollowUps::call(synced));
}

#[tokio::test]
async fn a_pr_leaving_draft_publishes_the_spaces_progress() {
    let follow_ups = last_read(vec![detailed(true, &[]), detailed(false, &[])]).await;
    assert_eq!(
        follow_ups,
        FollowUps::call(FollowUp::PublishProgress(fix()))
    );
}

#[tokio::test]
async fn a_lost_assignee_settles_the_agent_account_again_after_a_restart_too() {
    let reads = vec![detailed(false, &["agent"]), detailed(false, &[])];
    let agents = OwnAgents::default();
    let stored = crate::issue::agent_settles::stored_requests;
    let (follow_ups, stored) =
        last_read_after(Relation::Opened, &agents, None, reads, stored).await;
    assert_eq!(follow_ups, FollowUps::call(FollowUp::SettleAgents(fix())));
    assert_eq!(stored, std::collections::BTreeSet::from([fix()]));
}

#[tokio::test]
async fn a_new_conflict_of_an_owned_pr_cancels_its_runs() {
    let follow_ups = last_read(vec![
        at_base('b', false),
        at_base('c', true),
        at_base('c', true),
    ])
    .await;
    assert_eq!(follow_ups, conflict_actions());
}

fn conflict_actions() -> FollowUps {
    let conflict = Conflict {
        pr: PR.parse().unwrap(),
        head: "a".repeat(40).parse().unwrap(),
    };
    let head = PolledHead {
        pr: conflict.pr.clone(),
        head: conflict.head.clone(),
        local_branch: None,
        checks: Vec::new(),
    };
    let cancel = FollowUp::CancelConflictingRuns(fix(), vec![conflict]);
    let sync = FollowUp::SyncReviews(fix(), vec![head.clone()]);
    let post = FollowUp::PostHeadStatuses(fix(), vec![head]);
    FollowUps::call(cancel).then(post).then(sync)
}

#[tokio::test]
async fn a_read_that_changes_nothing_follows_up_with_nothing() {
    let follow_ups = last_read(vec![detailed(false, &[]), detailed(false, &[])]).await;
    assert_eq!(follow_ups, FollowUps::default());
}

#[tokio::test]
async fn an_assigned_pr_closing_in_a_space_with_its_own_agent_tells_its_coordinator() {
    let agents = OwnAgents::new([fix()], []);
    let closed = pr().with_state(Some(SnapshotState::Closed));
    let reads = vec![pr(), closed];
    let (follow_ups, told) =
        last_read_after(Relation::Assigned, &agents, None, reads, ends_told).await;
    assert_eq!(follow_ups, lead_alerted());
    assert!(
        told.len() == 1 && told[0].contains("closed unmerged"),
        "{told:?}"
    );
}

#[tokio::test]
async fn a_merge_before_the_first_background_read_counts_from_the_watchs_start() {
    let agents = OwnAgents::new([fix()], []);
    let merged = pr().with_state(Some(SnapshotState::Merged));
    let reads = vec![merged];
    let (follow_ups, told) =
        last_read_after(Relation::Assigned, &agents, Some(pr()), reads, ends_told).await;
    let synced = FollowUp::SyncRepository(RepositoryId::from("repo"));
    assert_eq!(follow_ups, FollowUps::call(synced).and(lead_alerted()));
    assert!(told.len() == 1 && told[0].contains("merged"), "{told:?}");
}

#[tokio::test]
async fn an_assigned_pr_ending_in_a_space_without_its_own_agent_alerts_nobody() {
    let closed = pr().with_state(Some(SnapshotState::Closed));
    let reads = vec![pr(), closed];
    let none = OwnAgents::default();
    let (follow_ups, told) =
        last_read_after(Relation::Assigned, &none, None, reads, ends_told).await;
    assert_eq!(follow_ups, FollowUps::default());
    assert!(told.is_empty(), "{told:?}");
}

#[tokio::test]
async fn a_rolled_back_poll_leaves_no_pr_end_alert() {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    store
        .write(move |tx| {
            seeds::ready_workspace(tx, "repo", fix().as_str(), "fix")?;
            lead_fix(tx)
        })
        .await
        .unwrap();
    let failed = store
        .write(move |tx| -> Result<()> {
            let registration = shoal_protocol::links::pr::Registration {
                kind: shoal_protocol::links::pr::RegistrationKind::Watch {
                    urls: vec![PR.parse()?],
                    merged_head: None,
                },
                error: None,
            };
            crate::pr::store_registration(tx, &fix(), Some(&registration));
            let agents = OwnAgents::new([fix()], []);
            let records = alerting();
            let polled = unsynced(&agents, &records);
            drop(record_baseline(
                tx,
                &fix(),
                vec![(PR.into(), pr())],
                &polled,
            )?);
            let closed = pr().with_state(Some(SnapshotState::Closed));
            drop(record_baseline(
                tx,
                &fix(),
                vec![(PR.into(), closed)],
                &polled,
            )?);
            assert_eq!(ends_told(&tx.state()).len(), 1);
            anyhow::bail!("the disk is full")
        })
        .await;
    failed.unwrap_err();
    assert!(ends_told(&store.state()).is_empty());
    assert!(observed_item(&store.state(), &fix(), PR).is_none());
}

fn pr() -> Snapshot {
    read(json!({"kind": "pr"}))
}

#[test]
fn a_watch_start_leaves_a_pr_merged_before_its_link_to_the_first_background_read() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    seeds::ready_workspace(tx, "repo", fix().as_str(), "fix").unwrap();
    let merged = pr().with_state(Some(SnapshotState::Merged));
    assert!(!start_baseline(tx, &fix(), PR, &merged).unwrap());
    assert!(observed_item(&tx.state(), &fix(), PR).is_none());
    assert!(start_baseline(tx, &fix(), PR, &pr()).unwrap());
    let baseline = observed_item(&tx.state(), &fix(), PR);
    assert_eq!(
        baseline.and_then(|baseline| baseline.state()),
        Some(SnapshotState::Open)
    );
}

#[tokio::test]
async fn a_taken_read_older_than_a_baseline_a_watch_start_set_up_leaves_it() {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let links = service(root.path(), store.clone(), "");
    let began = UnixTime::now() - std::time::Duration::from_secs(60);
    let linking = links.clone();
    let baseline = store.write(move |tx| {
        seeds::ready_workspace(tx, "repo", fix().as_str(), "fix")?;
        linking.record(tx, &fix(), Relation::Opened, LinkKind::Pr, PR, Some("Fix"))?;
        start_baseline(tx, &fix(), PR, &detailed(false, &["dev"]))?;
        Ok(observed_item(&tx.state(), &fix(), PR))
    });
    let baseline = serde_json::to_value(baseline.await.unwrap()).unwrap();
    let urls = [PR.to_owned()];
    (links.observed).note(&fix(), Record::Baseline, urls.iter(), UnixTime::now());

    let taken = HashMap::from([(PR.to_owned(), began)]);
    let older = vec![(PR.to_owned(), detailed(true, &[]))];
    let daemon = crate::stand_in::StandIn::default();
    let id = fix();
    let recorded = links.record_polled_baseline(&daemon, &id, older, &taken);
    assert_eq!(recorded.await.unwrap(), FollowUps::default());
    let after = observed_item(&store.state(), &fix(), PR);
    assert_eq!(serde_json::to_value(after).unwrap(), baseline);
}

#[tokio::test]
async fn a_space_acts_only_on_the_assigned_pr_when_it_also_follows_a_related_pr() {
    let mut fixture = crate::stand_in::fixture::Fixture::new("").await;
    let id = fixture.workspace("fix", "fix").await.id;
    fixture.watch(&id, PR).await;
    let related = "https://forge.example/team/repo/pulls/2";
    let item = shoal_protocol::model::LinkedItem {
        url: related.parse().unwrap(),
        title: None,
    };
    fixture
        .links
        .record_items(&id, vec![(Relation::Related, item)])
        .await
        .unwrap();
    let actions = fixture.store.write(move |tx| {
        lead_fix(tx)?;
        let (agents, records) = (OwnAgents::new([id.clone()], []), alerting());
        let poll = |read: Snapshot| {
            let observations = vec![(PR.to_owned(), read.clone()), (related.to_owned(), read)];
            record_baseline(tx, &id, observations, &unsynced(&agents, &records))
        };
        drop(poll(at_base('b', false))?);
        drop(poll(at_base('c', true))?);
        let conflict = poll(at_base('c', true))?;
        let merge = poll(pr().with_state(Some(SnapshotState::Merged)))?;
        Ok((conflict, merge))
    });
    let (conflict, merge) = actions.await.unwrap();
    assert_eq!(conflict, conflict_actions());
    let sync = FollowUp::SyncRepository(RepositoryId::from("repo"));
    assert_eq!(merge, FollowUps::call(sync).and(lead_alerted()));
}
