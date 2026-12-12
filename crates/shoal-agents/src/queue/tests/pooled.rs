//! Admission of the pooled starts the hub offers this machine, which a
//! claim then holds a slot for while the machine bids and prepares them.
use shoal_protocol::priority::Priority;

use super::*;
use crate::queue::pooled::{ClaimStep, ClaimedWork, PoolClaim, PooledOffer};

/// Have the hub offer this machine the pooled start of `space`, in the
/// fixture's repository, which `scarcity` machines fit.
async fn offer(fixture: &Fixture, space: &str, priority: Option<Priority>, scarcity: u32) {
    let repository = fixture.repository().await.id;
    fixture
        .recorded
        .pool_offers
        .lock()
        .unwrap()
        .push(PooledOffer {
            rank: None,
            space: space.to_owned().into(),
            name: space.into(),
            repository: Some(repository),
            priority,
            queued_at: crate::time::UnixTime::now(),
            scarcity,
            job: None,
        });
}

/// The spaces of the pooled starts this machine's admission bid for.
fn bids(fixture: &Fixture) -> Vec<String> {
    let claims = fixture.recorded.pool_claims.lock().unwrap();
    claims.iter().map(|claim| claim.space.to_string()).collect()
}

#[tokio::test]
async fn admission_bids_for_a_pooled_start_only_with_room_for_it() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let first = add(&fixture, "first").await;
    assert!(admitted(&first));
    offer(&fixture, "pooled", None, 2).await;
    dispatch(&fixture).await;
    assert!(bids(&fixture).is_empty(), "a full machine bids for nothing");
    let first = first.entry.unwrap().id;
    (fixture
        .agents
        .fail_queue_entry(&*fixture.daemon, &first, "gone"))
    .await
    .unwrap();
    dispatch(&fixture).await;
    assert_eq!(bids(&fixture), ["pooled"]);
    let displaces = fixture.recorded.pool_bids.lock().unwrap()["pooled"];
    assert!(
        !displaces,
        "without memory readings, memory leaves room for every start"
    );
}

#[tokio::test]
async fn local_work_queued_while_a_claim_prepares_waits_for_the_room_it_holds() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    offer(&fixture, "pooled", None, 2).await;
    dispatch(&fixture).await;
    assert_eq!(bids(&fixture), ["pooled"]);
    let local = add(&fixture, "local").await;
    assert!(!admitted(&local), "the bid holds the only slot");
    // Once the won start's launch waits in the queue as any other, its
    // claim holds no slot of its own.
    fixture.recorded.pool_claims.lock().unwrap()[0].step = ClaimStep::Recorded;
    dispatch(&fixture).await;
    assert!(started(&local.entry.unwrap().id));
}

#[tokio::test]
async fn a_pooled_start_of_higher_priority_goes_ahead_of_waiting_local_work() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let first = add(&fixture, "first").await.entry.unwrap().id;
    let waiting = add(&fixture, "waiting").await;
    assert!(!admitted(&waiting));
    offer(&fixture, "urgent", Some(Priority::URGENT), 3).await;
    (fixture
        .agents
        .fail_queue_entry(&*fixture.daemon, &first, "gone"))
    .await
    .unwrap();
    dispatch(&fixture).await;
    assert_eq!(bids(&fixture), ["urgent"]);
    assert!(!started(&waiting.entry.unwrap().id));
}

#[tokio::test]
async fn of_two_pooled_starts_the_one_fewer_machines_fit_is_bid_for_first() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    offer(&fixture, "anywhere", None, 3).await;
    offer(&fixture, "only-here", None, 1).await;
    dispatch(&fixture).await;
    assert_eq!(bids(&fixture), ["only-here"]);
}

#[tokio::test]
async fn a_claim_counts_toward_its_repositorys_limit() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 3);
    let repository = fixture.repository().await;
    fixture.configure_repository(&repository.id, "agent.max_heavy_running = 1\n");
    fixture
        .recorded
        .pool_claims
        .lock()
        .unwrap()
        .push(PoolClaim {
            space: "won".to_owned().into(),
            repository: Some(repository.id.clone()),
            step: ClaimStep::Bidding,
            work: ClaimedWork::Start,
        });
    let local = add(&fixture, "local").await;
    assert!(!admitted(&local));
}

#[tokio::test]
async fn a_pooled_job_of_a_repository_this_machine_lacks_holds_back_no_local_work() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let job = serde_json::from_value(serde_json::json!({
        "job": {"handle": "h1", "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "commit": "abc", "trigger": "other"},
    }))
    .unwrap();
    fixture
        .recorded
        .pool_offers
        .lock()
        .unwrap()
        .push(PooledOffer {
            rank: None,
            space: "unregistered".to_owned().into(),
            name: "unregistered".into(),
            repository: None,
            priority: None,
            queued_at: crate::time::UnixTime::now(),
            scarcity: 1,
            job: Some(job),
        });
    let local = add(&fixture, "local").await;
    assert!(admitted(&local), "the offer stops no admission pass");
    assert!(
        bids(&fixture).is_empty(),
        "this machine bids for no job it cannot run"
    );
}
