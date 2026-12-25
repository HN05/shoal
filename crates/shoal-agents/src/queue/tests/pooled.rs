//! Admission of the pooled starts the hub offers this machine, which a
//! claim then holds a slot for while the machine bids and prepares them.
use shoal_protocol::priority::Priority;

use super::*;
use crate::queue::pooled::{ClaimStep, ClaimedWork, PoolClaim, PooledOffer};

/// Have the hub offer this machine the pooled start of `space`, in the
/// fixture's repository, which `scarcity` machines fit.
async fn offer(fixture: &Fixture, space: &str, priority: Option<Priority>, scarcity: u32) {
    offer_blocked(fixture, space, (priority, scarcity), Vec::new()).await;
}

/// [`offer`] a start that waits for `blockers`.
async fn offer_blocked(
    fixture: &Fixture,
    space: &str,
    (priority, scarcity): (Option<Priority>, u32),
    blockers: Vec<shoal_protocol::progress::Blocker>,
) {
    let repository = fixture.repository().await.id;
    fixture
        .recorded
        .pool_offers
        .lock()
        .unwrap()
        .push(PooledOffer {
            blocker_revision: 0,
            number: Default::default(),
            rank: None,
            space: space.to_owned().into(),
            name: space.into(),
            repository: Some(repository),
            priority,
            queued_at: crate::time::UnixTime::now(),
            scarcity,
            job: None,
            blockers,
            mode: None,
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
    fixture.configure_repository(&repository.id, "agents.max_heavy_running = 1\n");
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
            asked_at_once: false,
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
            blocker_revision: 0,
            number: Default::default(),
            rank: None,
            space: "unregistered".to_owned().into(),
            name: "unregistered".into(),
            repository: None,
            priority: None,
            queued_at: crate::time::UnixTime::now(),
            scarcity: 1,
            job: Some(job),
            blockers: Vec::new(),
            mode: None,
        });
    let local = add(&fixture, "local").await;
    assert!(admitted(&local), "the offer stops no admission pass");
    assert!(
        bids(&fixture).is_empty(),
        "this machine bids for no job it cannot run"
    );
}

#[tokio::test]
async fn admission_bids_for_a_blocked_pooled_start_once_its_space_elsewhere_is_done() {
    use crate::queue::blockers::elsewhere::tests::listed;
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let working = listed("desk work", false, false);
    let blocker = shoal_protocol::progress::Blocker::Space(working.space.id.to_string());
    let mut done = working.clone();
    done.space.space_state = listed("", false, true).space.space_state;
    super::blockers::list_elsewhere(&fixture, vec![working]);
    offer_blocked(&fixture, "pooled", (None, 2), vec![blocker]).await;
    dispatch(&fixture).await;
    assert!(bids(&fixture).is_empty());
    super::blockers::list_elsewhere(&fixture, Vec::new());
    dispatch(&fixture).await;
    assert!(bids(&fixture).is_empty());
    super::blockers::list_elsewhere(&fixture, vec![done]);
    dispatch(&fixture).await;
    assert_eq!(bids(&fixture), ["pooled"]);
}

mod reservations;

const ISSUE: &str = "https://forge.test/team/app/issues/12";

/// Offer the pooled start of `space`, which waits for [`ISSUE`], and have a
/// lookup here find the issue closed.
async fn offer_with_closed_issue(fixture: &Fixture, space: &str) {
    use shoal_daemon_base::blockers::{Lookup, Lookups};
    let url: shoal_forge_types::items::reference::ItemRef = ISSUE.parse().unwrap();
    let blocker = shoal_protocol::progress::Blocker::from(url);
    offer_blocked(fixture, space, (None, 2), vec![blocker]).await;
    let daemon = &*fixture.daemon;
    let waited = fixture.agents.pooled_forge_blockers(daemon).await.unwrap();
    let target = (crate::state::BlockerKind::Issue, ISSUE.to_owned());
    let targets: Vec<_> = waited.targets().collect();
    assert_eq!(targets, [&target]);
    let lookups = Lookups::from([(target, Lookup::Cleared("closed".into()))]);
    fixture.agents.keep_pooled_forge_cleared(&waited, &lookups);
}

#[tokio::test]
async fn a_pooled_start_waits_for_its_issue_until_a_lookup_here_finds_it_closed() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let url: shoal_forge_types::items::reference::ItemRef = ISSUE.parse().unwrap();
    let blocker = shoal_protocol::progress::Blocker::from(url);
    offer_blocked(&fixture, "pooled", (None, 2), vec![blocker]).await;
    dispatch(&fixture).await;
    assert!(bids(&fixture).is_empty());
    fixture.recorded.pool_offers.lock().unwrap().clear();
    offer_with_closed_issue(&fixture, "pooled").await;
    dispatch(&fixture).await;
    assert_eq!(bids(&fixture), ["pooled"]);
}

#[tokio::test]
async fn a_readded_issue_needs_a_fresh_lookup_for_bidding_and_recording() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    offer_with_closed_issue(&fixture, "pooled").await;
    let offer = {
        let mut offers = fixture.recorded.pool_offers.lock().unwrap();
        offers[0].blocker_revision = 2;
        offers[0].clone()
    };
    dispatch(&fixture).await;
    assert!(bids(&fixture).is_empty(), "{:?}", bids(&fixture));
    let waits = fixture
        .agents
        .claimed_blockers(
            &*fixture.daemon,
            offer.repository.as_ref(),
            (&offer.space, offer.blocker_revision),
            offer.blockers.clone(),
        )
        .await
        .unwrap();
    assert_eq!(waits, offer.blockers);
}

/// The issue may reopen after a lookup found it closed for a pooled start:
/// a launch queued here since waits for the forge to say so again.
#[tokio::test]
async fn an_issue_a_pooled_start_found_closed_still_blocks_a_launch_queued_here() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1000);
    offer_with_closed_issue(&fixture, "pooled").await;
    let url: shoal_forge_types::items::reference::ItemRef = ISSUE.parse().unwrap();
    let request = QueueRequest {
        blockers: vec![shoal_protocol::progress::Blocker::from(url)],
        ..request(&fixture, "local", false).await
    };
    let admission = fixture.agents.queue_add(&*fixture.daemon, request).await;
    let admission = admission.unwrap();
    assert!(!admitted(&admission), "local waits for the issue");
    dispatch(&fixture).await;
    assert!(
        !started(&admission.entry.unwrap().id),
        "local waits for the issue"
    );
}

/// The machine that claims a pooled start records it without the items a
/// lookup here found cleared for that start, which may have reopened since.
#[tokio::test]
async fn a_claimed_start_leaves_out_the_issues_found_closed_for_it_alone() {
    let fixture = Fixture::new().await;
    offer_with_closed_issue(&fixture, "pooled").await;
    let url: shoal_forge_types::items::reference::ItemRef = ISSUE.parse().unwrap();
    let blockers = vec![shoal_protocol::progress::Blocker::from(url)];
    let repository = Some(fixture.repository().await.id);
    let claimed = |space: &'static str| {
        let blockers = blockers.clone();
        let (fixture, repository) = (&fixture, repository.clone());
        async move {
            let daemon = &*fixture.daemon;
            let pooled = SpaceId::from(space.to_owned());
            (fixture
                .agents
                .claimed_blockers(daemon, repository.as_ref(), (&pooled, 0), blockers))
            .await
            .unwrap()
        }
    };
    assert!(claimed("pooled").await.is_empty());
    assert_eq!(claimed("other").await, blockers);
}

#[tokio::test]
async fn a_claimed_start_keeps_missing_space_blockers() {
    use crate::queue::blockers::elsewhere::tests::listed;
    use shoal_protocol::progress::Blocker;
    let fixture = Fixture::new().await;
    let (working, done) = (listed("working", false, false), listed("done", false, true));
    let space = |id: &SpaceId| Blocker::Space(id.to_string());
    let blockers = vec![
        space(&working.space.id),
        space(&done.space.id),
        space(&SpaceId::generate()),
    ];
    let kept = space(&working.space.id);
    let missing = blockers[2].clone();
    super::blockers::list_elsewhere(&fixture, vec![working, done]);
    let repository = Some(fixture.repository().await.id);
    let pooled = SpaceId::from("pooled".to_owned());
    let left = (fixture.agents)
        .claimed_blockers(
            &*fixture.daemon,
            repository.as_ref(),
            (&pooled, 0),
            blockers,
        )
        .await
        .unwrap();
    assert_eq!(left, [kept, missing]);
}

/// A light agent's start, such as a light copy of a pooled workspace,
/// takes no heavy slot, here or from the pool.
#[tokio::test]
async fn admission_bids_for_a_light_pooled_start_beside_full_limits() {
    let fixture = Fixture::new().await;
    fixture.configure(
        "[machine]\nmax_heavy_agents = 1\n[machine.overload.disk]\nenabled = false\n\
         [modes.triage]\nweight = 'light'\n",
    );
    assert!(admitted(&add(&fixture, "busy").await));
    offer(&fixture, "heavy", None, 2).await;
    offer(&fixture, "light", None, 2).await;
    {
        let mut offers = fixture.recorded.pool_offers.lock().unwrap();
        offers.last_mut().unwrap().mode = Some("triage".into());
    }
    dispatch(&fixture).await;
    assert_eq!(bids(&fixture), ["light"]);
}

#[tokio::test]
async fn a_light_pooled_start_s_claim_leaves_its_heavy_slot_free() {
    let fixture = Fixture::new().await;
    fixture.configure(
        "[machine]\nmax_heavy_agents = 1\n[machine.overload.disk]\nenabled = false\n\
         [modes.triage]\nweight = 'light'\n",
    );
    offer(&fixture, "light", None, 2).await;
    {
        let mut offers = fixture.recorded.pool_offers.lock().unwrap();
        offers.last_mut().unwrap().mode = Some("triage".into());
    }
    dispatch(&fixture).await;
    let claimed: Vec<ClaimedWork> = (fixture.recorded.pool_claims.lock().unwrap().iter())
        .map(|claim| claim.work)
        .collect();
    assert_eq!(claimed, [ClaimedWork::LightStart]);
    fixture.recorded.pool_offers.lock().unwrap().clear();
    assert!(admitted(&add(&fixture, "local").await));
}

/// The hub offers a start no more once this machine bids for it, so a poll
/// before its claim is recorded keeps what was found cleared for it.
#[tokio::test]
async fn a_poll_between_bid_and_claim_keeps_what_was_found_cleared_for_it() {
    use shoal_daemon_base::blockers::Lookups;
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    offer_with_closed_issue(&fixture, "pooled").await;
    dispatch(&fixture).await;
    assert_eq!(bids(&fixture), ["pooled"]);
    fixture.recorded.pool_offers.lock().unwrap().clear();
    let daemon = &*fixture.daemon;
    let waits = fixture.agents.pooled_forge_blockers(daemon).await.unwrap();
    fixture
        .agents
        .keep_pooled_forge_cleared(&waits, &Lookups::new());
    let url: shoal_forge_types::items::reference::ItemRef = ISSUE.parse().unwrap();
    let blockers = vec![shoal_protocol::progress::Blocker::from(url)];
    let repository = Some(fixture.repository().await.id);
    let pooled = SpaceId::from("pooled".to_owned());
    let left = (fixture.agents)
        .claimed_blockers(daemon, repository.as_ref(), (&pooled, 0), blockers)
        .await
        .unwrap();
    assert!(left.is_empty(), "{left:?}");
}

/// Claim the start of `space`, which the hub granted this machine.
fn won(fixture: &Fixture, space: &shoal_ids::space_ids::SpaceId) {
    fixture
        .recorded
        .pool_claims
        .lock()
        .unwrap()
        .push(PoolClaim {
            space: space.clone(),
            repository: None,
            step: ClaimStep::Claimed,
            work: ClaimedWork::Start,
            asked_at_once: false,
        });
}

#[tokio::test]
async fn a_won_hand_over_starts_its_agent_in_the_slot_its_claim_holds() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    assert!(admitted(&add(&fixture, "first").await));
    let handed = add(&fixture, "handed").await;
    assert!(!admitted(&handed), "the one slot is taken");
    let entry = handed.entry.unwrap();
    let space = entry.space_id.clone().unwrap();
    won(&fixture, &space);
    (fixture.agents.start_won(&*fixture.daemon, &space))
        .await
        .unwrap();
    assert!(started(&entry.id));
}

#[tokio::test]
async fn a_space_this_machine_won_no_claim_of_waits_its_turn() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    assert!(admitted(&add(&fixture, "first").await));
    let waiting = add(&fixture, "waiting").await.entry.unwrap();
    let space = waiting.space_id.clone().unwrap();
    (fixture.agents.start_won(&*fixture.daemon, &space))
        .await
        .unwrap();
    assert!(!started(&waiting.id));
}
