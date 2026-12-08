use shoal_protocol::test_support;
use shoal_store::test_support::seeds;

use super::*;
use crate::queue::{Serving, last_seq};
use crate::stand_in::Fixture;
use crate::state::ExecutionState;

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
                        QueueState::Queued,
                    )
                };
                crate::queue::store::seeds::queue_entry(db, &launch)
            };
            insert("early")?;
            let queued_after = last_seq(db)?;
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
        requested_at: UnixTime::from_seconds(10),
        after_stop: false,
        resume: false,
    };
    let entries = (fixture.agents.store)
        .read(move |tx| waiting(tx, &HashMap::new(), &|_| Ok(false), &[review]))
        .await
        .unwrap();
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
fn a_seed_build_is_marked_as_one_and_takes_no_priority() {
    let waiting = |work| WaitingOneShot {
        id: String::from("oneshot:0").into(),
        repository: "repo".into(),
        serving: None,
        work,
        requested_at: UnixTime::from_seconds(10),
        after_stop: false,
        resume: false,
    };
    let seed = waiting(OneShotWork::Measured(crate::queue::state::Measured {
        kind: MeasuredKind::SeedBuild("task".into()),
        expected: 0,
    }));
    let (_, entry) = oneshot(&seed);
    assert!(matches!(entry.work, Work::SeedBuild), "{entry:?}");
    assert_eq!(entry.priority, None);
    let (_, entry) = oneshot(&waiting(OneShotWork::Review));
    assert!(
        matches!(entry.work, Work::OneShot { space: None }),
        "{entry:?}"
    );
}

#[tokio::test]
async fn a_queued_restore_reads_when_its_agents_prompt_cache_expires() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("stopped").await;
    let id = workspace.id.clone();
    let entries = (fixture.agents.store)
        .write(move |tx| {
            let mut agent = test_support::execution("agent", id.as_str());
            agent.state = ExecutionState::Unknown;
            agent.agent = Some("claude".into());
            seeds::execution(tx, &agent)?;
            crate::turn_state::store::put(
                tx,
                &id,
                &crate::turn_state::store::Recorded {
                    state: crate::state::AgentState::Idle,
                    execution: Some("agent".into()),
                    since: crate::time::UnixTime::from_seconds(1),
                    prompt_cache_expires_at: Some(crate::time::UnixTime::from_seconds(500)),
                    interrupted: false,
                },
            )?;
            let restore = crate::queue::store::seeds::QueueEntry {
                repository: Some("repo".into()),
                space: Some(id.clone()),
                execution: Some("agent".into()),
                name: "stopped".into(),
                created_at: UnixTime::from_seconds(1),
                ..crate::queue::store::seeds::QueueEntry::new(
                    "restore",
                    QueueKind::Restore,
                    QueueState::Queued,
                )
            };
            crate::queue::store::seeds::queue_entry(tx, &restore)?;
            waiting(tx, &Default::default(), &|_| Ok(false), &[])
        })
        .await
        .unwrap();
    let caches: Vec<_> = entries
        .iter()
        .map(|entry| entry.prompt_cache_until)
        .collect();
    assert_eq!(caches, [Some(UnixTime::from_seconds(500))]);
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
        },
        space_ids: Vec::new(),
        default_branch,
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
