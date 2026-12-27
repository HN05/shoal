use shoal_protocol::time::UnixTime;
use shoal_store::agent_queue::EntryState;

use super::*;
use crate::queue::{Serving, last_number};
use crate::stand_in::Fixture;

#[tokio::test]
async fn a_review_arrives_after_the_entries_queued_before_it_in_the_same_second() {
    let fixture = Fixture::new().await;
    let repo = fixture.repository().await;
    let id = repo.id.clone();
    let queued_after = (fixture.agents.store)
        .write(move |db| {
            let insert = |entry: &str| {
                let launch = crate::queue::store::seeds::QueueEntry {
                    repository: Some(id.clone()),
                    created_at: UnixTime::from_seconds(10),
                    ..crate::queue::store::seeds::QueueEntry::new(
                        entry,
                        QueueKind::Launch,
                        EntryState::Queued,
                    )
                };
                crate::queue::store::seeds::queue_entry(db, &launch)
            };
            insert("early")?;
            let queued_after = last_number(&db.state());
            insert("late")?;
            Ok(queued_after)
        })
        .await
        .unwrap();
    let review = WaitingOneShot {
        id: String::from("oneshot:0").into(),
        repository: repo.id.clone(),
        serving: Some(Serving {
            space: String::from("reviewed").into(),
            queued_after,
        }),
        work: crate::queue::state::OneShotWork::Review,
        weight: None,
        footprint: None,
        runs_for: None,
        requested_at: UnixTime::from_seconds(10),
        after_stop: false,
        resume: false,
        profile: None,
    };
    let entries = waiting(
        &fixture.agents.store.state(),
        &HashMap::new(),
        &|_| Ok(false),
        &[review],
    )
    .unwrap();
    let entries = in_arrival_order(entries);
    let arrived: Vec<_> = (entries.iter())
        .map(|entry| (entry.id.to_string(), entry.arrival))
        .collect();
    assert_eq!(
        arrived,
        [
            ("early".into(), 0),
            ("oneshot:0".into(), 1),
            ("late".into(), 2)
        ]
    );
}

#[test]
fn work_that_joined_the_queue_late_keeps_its_earlier_arrival() {
    let entry = |id: &str, seconds| Entry {
        id: id.into(),
        name: id.into(),
        priority: None,
        work: Work::OneShot { space: None },
        queued_at: UnixTime::from_seconds(seconds),
        arrival: 0,
        repository: None,
        areas: Vec::new(),
        scarcity: PINNED,
        awaits: Vec::new(),
    };
    let joined = vec![entry("newer", 20), entry("same", 20), entry("again", 10)];
    let arrived: Vec<_> = (in_arrival_order(joined).into_iter())
        .map(|entry| (entry.id.to_string(), entry.arrival))
        .collect();
    assert_eq!(
        arrived,
        [("again".into(), 0), ("newer".into(), 1), ("same".into(), 2)]
    );
}

#[test]
fn a_seed_build_is_marked_as_one_of_its_repository_and_takes_no_priority() {
    let waiting = |work| WaitingOneShot {
        id: String::from("oneshot:0").into(),
        repository: "repo".into(),
        serving: None,
        work,
        weight: None,
        footprint: None,
        runs_for: None,
        requested_at: UnixTime::from_seconds(10),
        after_stop: false,
        resume: false,
        profile: None,
    };
    let seed = waiting(OneShotWork::Measured(crate::queue::state::Measured {
        kind: MeasuredKind::SeedBuild {
            space: "task".into(),
            cache: "target".into(),
        },
        estimate: None,
        per_job: None,
        needs: Default::default(),
        exclusive: Vec::new(),
    }));
    let (_, entry) = oneshot(&seed);
    assert!(
        matches!(&entry.work, Work::SeedBuild { cache } if cache == "target"),
        "{entry:?}"
    );
    assert_eq!(entry.repository, Some("repo".into()));
    assert_eq!(entry.priority, None);
    let (_, entry) = oneshot(&waiting(OneShotWork::Review));
    assert!(
        matches!(entry.work, Work::OneShot { space: None }),
        "{entry:?}"
    );
}

/// A waiting job whose run `trigger` started, on the default branch or not.
fn job(trigger: Trigger, default_branch: bool) -> QueuedJob {
    QueuedJob {
        job: serde_json::from_value(serde_json::json!({
            "handle": "h", "id": 1, "run": 2, "name": "rust", "labels": ["shoal"],
        }))
        .unwrap(),
        run: JobRun {
            url: "https://forge.example/team/repo/actions/runs/2"
                .parse()
                .unwrap(),
            workflow: None,
            commit: "abc".into(),
            trigger,
            reference: None,
            fork: false,
        },
        space_ids: Vec::new(),
        default_branch,
        lower_bound: None,
    }
}

fn pull() -> Trigger {
    Trigger::Pull {
        number: crate::forge::numbers::PullNumber::new(4),
    }
}

#[test]
fn a_pr_job_on_a_conflicting_head_is_conflicting_and_on_another_checking() {
    assert_eq!(
        job_tier(&job(pull(), false), &|_| Ok(true)).unwrap(),
        Tier::Conflicting
    );
    assert_eq!(
        job_tier(&job(pull(), false), &|_| Ok(false)).unwrap(),
        Tier::Checking
    );
}

#[test]
fn a_failed_conflict_check_fails_the_ranking() {
    let failed = job_tier(&job(pull(), false), &|_| anyhow::bail!("unreadable"));
    assert!(failed.is_err());
}

#[test]
fn a_branch_job_never_asks_about_conflicts() {
    let asked = |_: &JobRun| -> Result<bool> { panic!("a branch job has no PR to conflict") };
    let branch = Trigger::Branch("topic".into());
    assert_eq!(
        job_tier(&job(branch.clone(), true), &asked).unwrap(),
        Tier::Checking
    );
    assert_eq!(job_tier(&job(branch, false), &asked).unwrap(), Tier::New);
}

#[test]
fn a_job_on_the_merge_queues_candidate_is_merging() {
    let tier = |branch: &str| {
        let job = job(Trigger::Branch(branch.into()), false);
        job_tier(&job, &|_| Ok(false)).unwrap()
    };
    assert_eq!(tier("shoal/queue/main"), Tier::Merging);
    assert_eq!(tier("shoal/queued"), Tier::New);
}
