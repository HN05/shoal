use serde_json::{Value, json};
use shoal_forge_types::{items::link::LinkKind, updates::SnapshotState};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::Relation;
use shoal_store::test_support::seeds;

use super::*;
use crate::{
    follow_ups::FollowUp,
    head_statuses::PolledHead,
    stand_in::service,
    wait::{conflict_cancels::Conflict, pr_ends::PrEnd},
};

mod changes;
mod polled;
mod related;
mod synced;

const PR: &str = "https://forge.example/team/repo/pulls/1";

/// A read of a space with `agents` of their own, following no merges, of
/// whose PRs the review sync delivers nothing.
fn unsynced(agents: &OwnAgents) -> BaselineRead<'_> {
    BaselineRead {
        merges: None,
        agents,
        synced: HashMap::new(),
    }
}

/// The follow-ups of the last of the background poll's `reads` of a PR the
/// workspace `fix` opened.
async fn last_read(reads: Vec<Snapshot>) -> FollowUps {
    last_read_of(Relation::Opened, &OwnAgents::default(), reads).await
}

/// The follow-ups of the last of the background poll's `reads` of a PR the
/// workspace `fix` links under `relation`, with `agents` of their own.
async fn last_read_of(relation: Relation, agents: &OwnAgents, reads: Vec<Snapshot>) -> FollowUps {
    last_read_after(relation, agents, None, reads).await
}

/// [`last_read_of`], once the workspace's watch started from the PR read as
/// `linked`.
async fn last_read_after(
    relation: Relation,
    agents: &OwnAgents,
    linked: Option<Snapshot>,
    reads: Vec<Snapshot>,
) -> FollowUps {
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
        match relation {
            // An assigned PR is linked through its watch.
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
        let mut follow_ups = FollowUps::default();
        for read in reads {
            let polled = unsynced(&agents);
            follow_ups = record_baseline(tx, &id, vec![(PR.into(), read)], &polled)?;
        }
        Ok(follow_ups)
    });
    follow_ups.await.unwrap()
}

/// An open PR read with `fields` over an empty one.
fn read(fields: Value) -> Snapshot {
    let mut record = json!({"comments": {}, "checks": {}, "conflict": null, "errors": {}});
    record
        .as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    let snapshot: Snapshot = serde_json::from_value(record).unwrap();
    snapshot.with_state(Some(SnapshotState::Open))
}

/// An open PR whose details show it in `draft` or not, assigned to
/// `assignees`.
fn detailed(draft: bool, assignees: &[&str]) -> Snapshot {
    read(json!({"details": {
        "title": "Fix", "body": "", "labels": [], "assignees": assignees, "draft": draft,
    }}))
}

/// An open PR at the head `a…` and the base commit spelled by `base`,
/// conflicting with it or not.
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
async fn a_lost_assignee_settles_the_agent_account_again() {
    let follow_ups = last_read(vec![detailed(false, &["agent"]), detailed(false, &[])]).await;
    assert_eq!(follow_ups, FollowUps::call(FollowUp::SettleAgents(fix())));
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
    let follow_ups = last_read_of(Relation::Assigned, &agents, vec![pr(), closed]).await;
    let told = FollowUp::TellPrEnded(fix_ended(PrEnd::Closed));
    assert_eq!(follow_ups, FollowUps::call(told));
}

#[tokio::test]
async fn a_merge_before_the_first_background_read_counts_from_the_watchs_start() {
    let agents = OwnAgents::new([fix()], []);
    let merged = pr().with_state(Some(SnapshotState::Merged));
    let follow_ups = last_read_after(Relation::Assigned, &agents, Some(pr()), vec![merged]).await;
    let told = FollowUp::TellPrEnded(fix_ended(PrEnd::Merged));
    let synced = FollowUp::SyncRepository(RepositoryId::from("repo"));
    assert_eq!(follow_ups, FollowUps::call(synced).then(told));
}

/// An open PR, read as one.
fn pr() -> Snapshot {
    read(json!({"kind": "pr"}))
}

/// The PR of the workspace `fix`, which ended as `end`.
fn fix_ended(end: PrEnd) -> crate::wait::pr_ends::PrEnded {
    crate::wait::pr_ends::PrEnded {
        id: fix(),
        name: SpaceName::from("fix".to_owned()),
        url: PR.to_owned(),
        end,
    }
}

#[test]
fn a_watch_start_leaves_a_pr_merged_before_its_link_to_the_first_background_read() {
    // That read follows the merge's runs, which a merged baseline would hide.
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
    // The background poll took a read that began before the watch start.
    let began = UnixTime::now() - std::time::Duration::from_secs(60);
    let linking = links.clone();
    let baseline = store.write(move |tx| {
        seeds::ready_workspace(tx, "repo", fix().as_str(), "fix")?;
        linking.record(tx, &fix(), Relation::Opened, LinkKind::Pr, PR, Some("Fix"))?;
        // A watch start sets up a newer baseline of the PR meanwhile.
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
        let agents = OwnAgents::new([id.clone()], []);
        let poll = |read: Snapshot| {
            let observations = vec![(PR.to_owned(), read.clone()), (related.to_owned(), read)];
            record_baseline(tx, &id, observations, &unsynced(&agents))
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
    let told = FollowUp::TellPrEnded(fix_ended(PrEnd::Merged));
    assert_eq!(merge, FollowUps::call(sync).then(told));
}
