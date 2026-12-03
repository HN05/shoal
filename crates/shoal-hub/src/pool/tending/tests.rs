use std::{collections::HashMap, time::Duration};

use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::{
        pool::{Claim, Claimable, PoolEntry, PooledTask, PooledWork},
        routing::Vouched,
    },
    launches::Launch,
};
use shoal_schedule::{
    placement::snapshot::{Capacity, Lifetime, Request},
    priority::Priority,
};
use tokio::time::Instant;

use super::{Here, Tending, UNLISTED_FOR, has_room, next_claim, tend, unlisted};
use crate::pool::steps::Step;
use crate::{daemon::PooledStart, time::UnixTime};

fn member(id: &str) -> MemberId {
    id.to_owned().into()
}

fn task(space: &str, priority: Option<Priority>, queued_at: i64) -> PooledTask {
    PooledTask {
        space: space.to_owned().into(),
        number: 3.into(),
        name: "child".parse().unwrap(),
        request: Request {
            origin: None,
            base: None,
            agent: None,
            lifetime: Lifetime::Lasting,
            caller: member("laptop"),
            parent: None,
            skipped: Vec::new(),
            origin_elsewhere: false,
        },
        pinned: None,
        priority,
        queued_at: UnixTime::from_seconds(queued_at),
        work: PooledWork::Start {
            launch: Box::new(Launch::default()),
            caller: Vouched::User,
        },
    }
}

/// A task `holder` holds, claimed by `claimer` if any.
fn entry(holder: &str, claimer: Option<&str>) -> PoolEntry {
    PoolEntry {
        task: task("pooled", None, 0),
        holder: member(holder),
        pooled_at: UnixTime::from_seconds(0),
        claim: claimer.map(|machine| Claim {
            machine: member(machine),
            at: UnixTime::from_seconds(1),
        }),
        withdrawn: false,
        ended: false,
    }
}

/// What a machine knows of a start that stands here as `start`, at
/// `step`.
fn here(start: Option<PooledStart>, step: Option<Step>) -> Here {
    Here {
        start,
        priority: None,
        step,
    }
}

#[test]
fn a_claimer_takes_the_task_out_once_its_agent_started_and_its_holder_then_too() {
    let claimed = entry("laptop", Some("server"));
    let started = here(Some(PooledStart::Started), Some(Step::Claimed));
    assert_eq!(
        tend(&claimed, &member("server"), started, true),
        Tending::Unpool
    );
    let preparing = here(Some(PooledStart::Preparing), Some(Step::Claimed));
    assert_eq!(
        tend(&claimed, &member("server"), preparing, true),
        Tending::Nothing
    );
    // The holder retires its record, then takes the ended task out.
    let waits = here(Some(PooledStart::Waits), None);
    assert_eq!(
        tend(&claimed, &member("laptop"), waits, true),
        Tending::Retire
    );
    let ended = PoolEntry {
        ended: true,
        ..entry("laptop", Some("server"))
    };
    let retired = here(None, Some(Step::Retired));
    assert_eq!(
        tend(&ended, &member("laptop"), retired, true),
        Tending::Unpool
    );
    assert_eq!(
        tend(&ended, &member("server"), started, true),
        Tending::Nothing
    );
}

#[test]
fn a_claimer_resumes_a_claim_it_never_recorded_or_released() {
    let claimed = entry("laptop", Some("server"));
    let lost = here(None, Some(Step::Claiming));
    assert_eq!(
        tend(&claimed, &member("server"), lost, true),
        Tending::Resume
    );
    let unrecorded = here(Some(PooledStart::Preparing), Some(Step::Claiming));
    assert_eq!(
        tend(&claimed, &member("server"), unrecorded, true),
        Tending::Recorded
    );
    // The holder's own claim whose answer it lost.
    let own = entry("laptop", Some("laptop"));
    let waits = here(Some(PooledStart::Waits), Some(Step::Claiming));
    assert_eq!(tend(&own, &member("laptop"), waits, true), Tending::Release);
}

#[test]
fn a_claimer_whose_recorded_space_went_takes_the_task_out() {
    let claimed = entry("laptop", Some("server"));
    let removed = here(None, Some(Step::Claimed));
    assert_eq!(
        tend(&claimed, &member("server"), removed, true),
        Tending::Unpool
    );
}

#[test]
fn a_claimer_that_admits_no_new_work_returns_the_task_until_it_did() {
    let claimed = entry("laptop", Some("server"));
    let preparing = here(Some(PooledStart::Preparing), Some(Step::Claimed));
    assert_eq!(
        tend(&claimed, &member("server"), preparing, false),
        Tending::Return
    );
    // A return that failed halfway goes on.
    let returning = here(None, Some(Step::Returning));
    assert_eq!(
        tend(&claimed, &member("server"), returning, true),
        Tending::Return
    );
}

#[test]
fn a_holder_records_a_start_waiting_again_once_the_hub_returned_its_claim() {
    let returned = entry("server", None);
    let preparing = here(Some(PooledStart::Preparing), Some(Step::Claimed));
    assert_eq!(
        tend(&returned, &member("server"), preparing, true),
        Tending::Rewait
    );
}

#[test]
fn a_returned_claim_that_was_never_recorded_waits_again_rather_than_going() {
    let returned = entry("server", None);
    let lost = here(None, Some(Step::Claiming));
    assert_eq!(
        tend(&returned, &member("server"), lost, true),
        Tending::Rewait
    );
}

#[test]
fn the_holder_keeps_a_waiting_task_at_the_priority_set_on_its_space() {
    let unclaimed = entry("laptop", None);
    let set = Here {
        priority: Some(Priority::URGENT),
        ..here(Some(PooledStart::Waits), None)
    };
    assert_eq!(
        tend(&unclaimed, &member("laptop"), set, true),
        Tending::Reprioritize(Priority::URGENT)
    );
    let unset = here(Some(PooledStart::Waits), None);
    assert_eq!(
        tend(&unclaimed, &member("laptop"), unset, true),
        Tending::Nothing
    );
}

#[test]
fn the_holder_takes_an_unclaimed_task_out_once_its_space_or_launch_went() {
    let unclaimed = entry("laptop", None);
    assert_eq!(
        tend(&unclaimed, &member("laptop"), here(None, None), true),
        Tending::Unpool
    );
    // Another machine leaves the holder's task alone.
    assert_eq!(
        tend(&unclaimed, &member("server"), here(None, None), true),
        Tending::Nothing
    );
}

#[test]
fn a_holder_that_removed_a_claimed_start_withdraws_it_and_its_claimer_ends_it() {
    let claimed = entry("laptop", Some("server"));
    // A disposable removal leaves no record; the holder never retired it.
    assert_eq!(
        tend(&claimed, &member("laptop"), here(None, None), true),
        Tending::Withdraw
    );
    // A retirement is no removal.
    let retired = here(None, Some(Step::Retired));
    assert_eq!(
        tend(&claimed, &member("laptop"), retired, true),
        Tending::Nothing
    );
    let withdrawn = PoolEntry {
        withdrawn: true,
        ..claimed
    };
    assert_eq!(
        tend(&withdrawn, &member("laptop"), here(None, None), true),
        Tending::Nothing
    );
    let preparing = here(Some(PooledStart::Preparing), Some(Step::Claimed));
    assert_eq!(
        tend(&withdrawn, &member("server"), preparing, true),
        Tending::End
    );
}

fn room(heavy_free: u32, heavy_waiting: u32) -> Capacity {
    Capacity {
        heavy_free,
        heavy_waiting,
        ..Capacity::default()
    }
}

#[test]
fn a_machine_claims_only_beside_the_heavy_work_it_has_waiting() {
    assert!(has_room(&room(2, 1)));
    assert!(!has_room(&room(1, 1)));
    let paused = Capacity {
        paused: Some(UnixTime::from_seconds(1)),
        ..room(2, 0)
    };
    assert!(!has_room(&paused));
}

fn claimable(space: &str, priority: Option<Priority>, queued_at: i64, delay: u64) -> Claimable {
    Claimable {
        task: task(space, priority, queued_at),
        delay_seconds: delay,
    }
}

#[test]
fn the_next_claim_is_the_highest_priority_then_the_longest_queued() {
    let now = Instant::now();
    let tasks = [
        claimable("newer", None, 20, 0),
        claimable("older", None, 10, 0),
        claimable("urgent", Some(Priority::URGENT), 30, 0),
    ];
    let next = next_claim(&tasks, &HashMap::new(), now).unwrap();
    assert_eq!(next.task.space.as_str(), "urgent");
    let next = next_claim(&tasks[..2], &HashMap::new(), now).unwrap();
    assert_eq!(next.task.space.as_str(), "older");
}

#[test]
fn a_claim_waits_out_its_delay_from_when_the_machine_first_saw_it() {
    let now = Instant::now();
    let tasks = [claimable("pooled", None, 10, 15)];
    let seen = HashMap::from([(tasks[0].task.space.clone(), now)]);
    assert!(next_claim(&tasks, &seen, now).is_none());
    let later = now + Duration::from_secs(15);
    assert!(next_claim(&tasks, &seen, later).is_some());
}

#[test]
fn a_launch_goes_on_here_once_the_pool_has_long_not_listed_its_start() {
    let queued = UnixTime::from_seconds(100);
    let placeholders = [
        ("listed".to_owned().into(), queued),
        ("unlisted".to_owned().into(), queued),
    ];
    let mut listed = entry("laptop", None);
    listed.task.space = "listed".to_owned().into();
    let entries = [listed];
    let soon = queued + UNLISTED_FOR - Duration::from_secs(1);
    assert!(unlisted(&placeholders, &entries, soon).is_empty());
    let later = queued + UNLISTED_FOR;
    let spaces: Vec<String> = (unlisted(&placeholders, &entries, later).into_iter())
        .map(|space| space.to_string())
        .collect();
    assert_eq!(spaces, ["unlisted"]);
}
