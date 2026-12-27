use shoal_protocol::runs::CommandKey;

use super::*;
use crate::{
    queue::state::{Measured, MeasuredKind},
    stand_in::Fixture,
};

/// A state without records.
fn bare() -> State {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    tx.state().clone()
}

fn needs() -> CacheNeeds {
    CacheNeeds::Command {
        demands: vec![Demand {
            cache: "target".into(),
            limit: None,
        }],
        revision: Some("abc".into()),
    }
}

fn waiting(work: OneShotWork, resume: bool) -> WaitingOneShot {
    WaitingOneShot {
        id: String::from("oneshot:0").into(),
        repository: "repo".into(),
        serving: None,
        work,
        weight: None,
        footprint: None,
        runs_for: None,
        requested_at: UnixTime::from_seconds(10),
        after_stop: false,
        resume,
        profile: None,
    }
}

fn command(needs: CacheNeeds) -> OneShotWork {
    OneShotWork::Measured(Measured {
        kind: MeasuredKind::Command(CommandKey::Named("test".into())),
        estimate: None,
        per_job: None,
        needs,
        exclusive: Vec::new(),
    })
}

#[test]
fn a_run_that_needs_caches_is_a_consumer_since_its_request() {
    let run = waiting(command(needs()), false);
    assert_eq!(
        super::run(&bare(), &run),
        Some(Consumer {
            entry: String::from("oneshot:0").into(),
            repository: "repo".into(),
            since: UnixTime::from_seconds(10),
            work: ConsumerWork::Run(needs()),
            behind: Vec::new(),
        })
    );
}

#[test]
fn work_that_started_or_needs_no_cache_is_no_consumer() {
    let resume = waiting(command(needs()), true);
    let without = waiting(command(CacheNeeds::default()), false);
    let review = waiting(OneShotWork::Review, false);
    for work in [resume, without, review] {
        assert_eq!(super::run(&bare(), &work), None);
    }
}

#[tokio::test]
async fn a_queued_launch_of_a_space_is_a_consumer_since_it_was_queued() {
    use crate::queue::store::seeds::{QueueEntry, queue_entry};
    use shoal_store::{agent_queue::EntryState, test_support::seeds};

    let fixture = Fixture::new().await;
    let repo = fixture.repository().await;
    let id = repo.id.clone();
    (fixture.agents.store)
        .write(move |db| {
            seeds::bare_space(db, &"launched".into())?;
            let entry = QueueEntry {
                repository: Some(id),
                space: Some("launched".into()),
                created_at: UnixTime::from_seconds(10),
                ..QueueEntry::new("queued", QueueKind::Launch, EntryState::Queued)
            };
            queue_entry(db, &entry)
        })
        .await
        .unwrap();
    assert_eq!(
        consumers(&fixture.agents.store.state(), &[]),
        [Consumer {
            entry: String::from("queued").into(),
            repository: repo.id,
            since: UnixTime::from_seconds(10),
            work: ConsumerWork::Launch("launched".into()),
            behind: Vec::new(),
        }]
    );
}
