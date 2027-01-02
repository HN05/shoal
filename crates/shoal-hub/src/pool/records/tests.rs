use rusqlite::Connection;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceNumber};
use shoal_protocol::{hub::pool::PooledTask, test_support::pooled_task};
use shoal_store::State;

use super::{
    Found, Granted, Pooled, Put, change, claim, confirm, entries, forget, forget_receipt, granted,
    oldest_first, put, take,
};
use crate::{kept_messages, time::UnixTime};

pub(super) fn pooled() -> Vec<Pooled> {
    let message = serde_json::json!({"name": "repo"});
    let pooled = |space: &str, number, release, grant| Pooled {
        space_id: space.to_owned().into(),
        number: SpaceNumber::new(number),
        grant,
        task: kept_messages::kept_by(release, &message),
        pooled_at: UnixTime::from_seconds(1_700_000_000),
        stopped: false,
    };
    let granted = |bid: Option<&str>| Granted {
        machine: member("laptop"),
        at: UnixTime::from_seconds(1_700_000_060),
        bid: bid.map(|bid| bid.to_owned().into()),
    };
    vec![
        pooled("space-0", 1, Some("0.22.1"), Some(granted(None))),
        pooled("space-1", 2, None, None),
        Pooled {
            stopped: true,
            ..pooled("space-2", 3, None, None)
        },
        pooled("space-3", 4, None, Some(granted(Some("bid-3")))),
    ]
}

fn database() -> Connection {
    crate::test_support::with_machines(&["desk", "laptop", "server"])
}

fn member(id: &str) -> MemberId {
    id.to_owned().into()
}

fn task() -> PooledTask {
    pooled_task("pooled", 7, "laptop", (None, 10))
}

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn granted_to(state: &State) -> Option<MemberId> {
    let entries = entries(state);
    entries[0].grant.as_ref().map(|grant| grant.machine.clone())
}

#[test]
fn a_stale_bid_cannot_grant_a_changed_start() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let mut task = task();
    let shoal_protocol::hub::pool::PooledWork::Start { edits, .. } = &mut task.work else {
        unreachable!()
    };
    edits.revision = 2;
    put(&tx, &member("laptop"), &task, at(20)).unwrap();
    let bid = |revision| {
        super::claim_at(
            &tx,
            &task.space,
            (&member("server"), None),
            revision,
            at(30),
        )
        .unwrap()
    };
    assert!(bid(1).is_none());
    assert_eq!(granted_to(&tx.state()), None);
    assert_eq!(bid(2).unwrap().blocker_revision(), 2);
}

#[test]
fn a_start_the_user_asked_for_says_so_to_the_machine_granted_it() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    let server = member("server");
    let won = claim(&tx, &task().space, &server, at(30)).unwrap().unwrap();
    assert!(!won.asked_at_once());
    assert!(super::ask_at_once(&tx, won).unwrap().asked_at_once());
    let granted = super::granted(&tx.state(), &server);
    assert!(granted[0].task.asked_at_once(), "{granted:?}");
}

#[test]
fn one_machine_is_granted_a_task_and_another_finds_it_taken() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    let first = claim(&tx, &task().space, &member("server"), at(30)).unwrap();
    assert_eq!(first.unwrap().number, 7);
    let second = claim(&tx, &task().space, &member("desk"), at(30)).unwrap();
    assert!(second.is_none(), "the task stays granted to the server");
    assert_eq!(granted_to(&tx.state()), Some(member("server")));
}

#[test]
fn a_granted_task_comes_back_to_its_claimer_after_a_lost_answer() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    claim(&tx, &task().space, &member("server"), at(30)).unwrap();
    let again = claim(&tx, &task().space, &member("server"), at(40)).unwrap();
    assert!(
        again.is_some(),
        "a claimer that never heard the grant claims it again"
    );
    let grants = granted(&tx.state(), &member("server"));
    assert_eq!(grants[0].grant.as_ref().unwrap().at, at(30));
}

#[test]
fn a_confirmation_drops_the_task_only_for_its_claimer() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    claim(&tx, &task().space, &member("server"), at(30)).unwrap();
    assert!(!confirm(&tx, &task().space, &member("desk"), true).unwrap());
    assert_eq!(entries(&tx.state()).len(), 1);
    assert!(confirm(&tx, &task().space, &member("server"), true).unwrap());
    assert!(entries(&tx.state()).is_empty());
}

#[test]
fn a_send_of_a_task_another_machine_was_granted_adds_nothing() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    claim(&tx, &task().space, &member("server"), at(30)).unwrap();
    let renamed = task().named("renamed".parse().unwrap());
    let other = put(&tx, &member("desk"), &renamed, at(40)).unwrap();
    assert_eq!(other, Put::Granted);
    assert_eq!(granted_to(&tx.state()), Some(member("server")));
}

#[test]
fn a_change_or_removal_waits_while_a_machine_is_granted_the_task() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    let renamed = change(&tx, &task().space, |task| {
        Ok(Some(task.named("renamed".parse().unwrap())))
    });
    assert!(matches!(renamed.unwrap(), Found::Waiting(task) if task.name.as_str() == "renamed"));
    claim(&tx, &task().space, &member("server"), at(30)).unwrap();
    let taken = take(&tx, &task().space).unwrap();
    assert!(matches!(taken, Found::Granted(machine) if machine == member("server")));
    forget(&tx, &member("server")).unwrap();
    let taken = take(&tx, &task().space).unwrap();
    assert!(
        matches!(taken, Found::Waiting(_)),
        "a machine that left holds no grant"
    );
    assert!(matches!(take(&tx, &task().space).unwrap(), Found::Absent));
}

#[test]
fn the_pool_lists_its_tasks_oldest_first() {
    let pooled = vec![
        (at(30), "b".to_owned().into(), "newer"),
        (at(10), "c".to_owned().into(), "older"),
        (at(10), "a".to_owned().into(), "older, first by ID"),
    ];
    assert_eq!(
        oldest_first(pooled),
        ["older, first by ID", "older", "newer"]
    );
}

#[test]
fn a_send_its_caller_retries_after_a_claim_adds_nothing() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    claim(&tx, &task().space, &member("server"), at(30)).unwrap();
    confirm(&tx, &task().space, &member("server"), true).unwrap();
    let again = put(&tx, &member("laptop"), &task(), at(40)).unwrap();
    assert_eq!(again, Put::Repeated, "the server records the space now");
    assert!(entries(&tx.state()).is_empty());
}

#[test]
fn a_send_retried_after_a_cancel_stays_cancelled() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    take(&tx, &task().space).unwrap();
    let again = put(&tx, &member("laptop"), &task(), at(30)).unwrap();
    assert_eq!(again, Put::Repeated);
    assert!(entries(&tx.state()).is_empty(), "the cancel stands");
    forget_receipt(&tx, &task().space, &member("laptop"));
    let after = put(&tx, &member("laptop"), &task(), at(40)).unwrap();
    assert_eq!(
        after,
        Put::Kept,
        "a receipt goes once its sender sends the task no more"
    );
}

#[test]
fn a_send_of_a_space_another_machine_records_adds_nothing() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    claim(&tx, &task().space, &member("desk"), at(30)).unwrap();
    confirm(&tx, &task().space, &member("desk"), true).unwrap();
    let late = put(&tx, &member("server"), &task(), at(40)).unwrap();
    assert_eq!(late, Put::Granted, "the desk keeps the space's number");
}

#[test]
fn a_refused_start_leaves_no_number_kept_for_its_claimer() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    claim(&tx, &task().space, &member("server"), at(30)).unwrap();
    confirm(&tx, &task().space, &member("server"), false).unwrap();
    assert!(entries(&tx.state()).is_empty());
    let kept = crate::directory::recorded_elsewhere(&tx.state(), &member("desk"), &task().space);
    assert!(!kept, "no number stays kept for a space nobody records");
}

#[test]
fn a_grant_hands_the_space_to_its_claimer_and_a_refusal_takes_it_back() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let claimer = |tx: &shoal_store::Write<'_>| -> Option<String> {
        let claimant = crate::directory::space_claims::claimant(&tx.state(), &task().space);
        claimant.map(|claimant| claimant.to_string())
    };
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    claim(&tx, &task().space, &member("server"), at(30)).unwrap();
    assert_eq!(
        claimer(&tx).as_deref(),
        Some("server"),
        "the directory follows the claimer before its first report"
    );
    confirm(&tx, &task().space, &member("server"), false).unwrap();
    assert_eq!(claimer(&tx), None, "a refused start claims nothing");
}

fn working(
    space: &str,
    number: u32,
    parent: Option<&str>,
    claim: shoal_protocol::links::issue::Claim,
) -> PooledTask {
    let mut task = pooled_task(space, number, "laptop", (None, 10));
    task.issues = vec!["https://forge.example/team/repo/issues/12".parse().unwrap()];
    task.parent = parent
        .unwrap_or(shoal_ids::space_ids::SpaceId::ROOT)
        .to_owned()
        .into();
    let shoal_protocol::hub::pool::PooledWork::Start { launch, .. } = &mut task.work else {
        panic!("the pooled task is a start");
    };
    launch.claim = claim;
    task
}

#[test]
fn a_pooled_plan_reserves_planning_alongside_an_implementation() {
    use shoal_protocol::links::issue::Claim;
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let plan = |space, number| {
        let mut task = working(space, number, None, Claim::Sole);
        task.planning = task.issues.pop();
        task
    };
    put(&tx, &member("laptop"), &plan("first", 7), at(10)).unwrap();
    let worker = working("worker", 8, None, Claim::Sole);
    put(&tx, &member("desk"), &worker, at(20)).unwrap();
    let duplicate = put(&tx, &member("desk"), &plan("second", 9), at(30));
    let refused = format!("{:#}", duplicate.unwrap_err());
    assert!(refused.contains("pooled space s7"), "{refused}");
}

#[test]
fn a_second_sole_claim_of_a_pooled_issue_is_refused() {
    use shoal_protocol::links::issue::Claim;
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(
        &tx,
        &member("laptop"),
        &working("first", 7, None, Claim::Sole),
        at(10),
    )
    .unwrap();
    let second = put(
        &tx,
        &member("desk"),
        &working("second", 8, None, Claim::Sole),
        at(20),
    );
    let refused = format!("{:#}", second.unwrap_err());
    assert!(refused.contains("pooled space s7"), "{refused}");
    let child = working("child", 10, Some("first"), Claim::Sole);
    assert_eq!(
        put(&tx, &member("desk"), &child, at(30)).unwrap(),
        Put::Kept,
        "a space below the worker takes the issue on"
    );
    let shared = put(
        &tx,
        &member("desk"),
        &working("shared", 9, None, Claim::Shared),
        at(40),
    );
    assert_eq!(shared.unwrap(), Put::Kept, "a shared claim goes beside it");
}

#[test]
fn a_sole_claim_below_a_recorded_space_of_the_worker_s_line_is_kept() {
    use shoal_protocol::links::issue::Claim;
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(
        &tx,
        &member("laptop"),
        &working("first", 7, None, Claim::Sole),
        at(10),
    )
    .unwrap();
    let recorded = serde_json::json!({
        "name": "recorded", "parent": "first", "status": "working", "reported_at": 0,
    });
    crate::test_support::record_listed_space(&tx, "server", ("recorded", 8), &recorded).unwrap();
    let below = working("below", 9, Some("recorded"), Claim::Sole);
    assert_eq!(
        put(&tx, &member("desk"), &below, at(20)).unwrap(),
        Put::Kept
    );
}

#[test]
fn a_repeated_send_settles_its_assignees_again() {
    assert!(
        Put::Repeated.settles(),
        "a crash may have cut off the first"
    );
    assert!(Put::Kept.settles());
    assert!(!Put::Granted.settles(), "the claimer settles them");
}

#[test]
fn a_return_puts_back_only_the_grant_it_names() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    let (server, desk) = (member("server"), member("desk"));
    let (first, second) = ("first".to_owned().into(), "second".to_owned().into());
    let space = &task().space;
    let grant = |machine, bid| super::claim_at(&tx, space, (machine, Some(bid)), 0, at(30));
    assert!(grant(&server, &first).unwrap().is_some());
    super::give_back(&tx, space, (&server, Some(&first))).unwrap();
    assert_eq!(granted_to(&tx.state()), None);
    let kept = &entries(&tx.state())[0].task;
    assert_eq!((&kept.space, kept.number), (space, task().number));

    assert!(grant(&server, &second).unwrap().is_some());
    for (machine, bid) in [
        (&server, Some(&first)),
        (&server, None),
        (&desk, Some(&second)),
    ] {
        super::give_back(&tx, space, (machine, bid)).unwrap();
        assert!(super::grants_to(
            &tx.state(),
            space,
            (&server, Some(&second))
        ));
    }
}

#[test]
fn a_repeated_claim_keeps_the_bid_the_grant_names() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(20)).unwrap();
    let server = member("server");
    let (first, second) = ("first".to_owned().into(), "second".to_owned().into());
    for bid in [&first, &second] {
        let won = super::claim_at(&tx, &task().space, (&server, Some(bid)), 0, at(30)).unwrap();
        assert!(won.is_some());
    }
    assert!(super::grants_to(
        &tx.state(),
        &task().space,
        (&server, Some(&first))
    ));
}

#[test]
fn a_refused_handover_is_available_to_another_bidder_under_the_same_number() {
    use crate::packages::handovers::{decide::Event, records};
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let task = crate::test_support::handed_task("handed");
    let (from, winner) = (member("laptop"), member("desk"));
    let handed = (&from, &task.space);
    let _ = records::change(&tx, handed, Event::TakenOver { connected: false }).unwrap();
    super::keep_handover(&tx, &task, at(20)).unwrap();
    claim(&tx, &task.space, &winner, at(21)).unwrap().unwrap();
    let (continues, _) = records::continue_won(&tx, handed, &winner).unwrap();
    assert!(continues);
    assert_eq!(granted_to(&tx.state()), Some(winner));
    let _ = records::change(&tx, handed, Event::Refused).unwrap();
    let offered = super::entry_of(&tx.state(), &task.space).unwrap();
    assert!(offered.grant.is_none());
    let again = claim(&tx, &task.space, &member("server"), at(22))
        .unwrap()
        .unwrap();
    assert_eq!((again.space, again.number), (task.space, task.number));
}
