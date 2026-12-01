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

use super::{Tending, UNLISTED_FOR, has_room, next_claim, tend, unlisted};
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
    }
}

#[test]
fn a_claimer_takes_the_task_out_of_the_pool_once_its_agent_started() {
    let claimed = entry("laptop", Some("server"));
    let started = Some(PooledStart::Started);
    assert_eq!(
        tend(&claimed, &member("server"), (started, None), true),
        Tending::Unpool
    );
    let preparing = Some(PooledStart::Preparing);
    assert_eq!(
        tend(&claimed, &member("server"), (preparing, None), true),
        Tending::Nothing
    );
}

#[test]
fn a_claimer_that_admits_no_new_work_returns_the_task() {
    let claimed = entry("laptop", Some("server"));
    let preparing = Some(PooledStart::Preparing);
    assert_eq!(
        tend(&claimed, &member("server"), (preparing, None), false),
        Tending::Unclaim
    );
}

#[test]
fn a_machine_records_a_start_waiting_again_once_the_hub_returned_its_claim() {
    // Its claim went back as it announced a sleep; it now holds the task.
    let returned = entry("server", None);
    let preparing = Some(PooledStart::Preparing);
    assert_eq!(
        tend(&returned, &member("server"), (preparing, None), true),
        Tending::Rewait
    );
}

#[test]
fn the_holder_keeps_a_waiting_task_at_its_spaces_priority() {
    let unclaimed = entry("laptop", None);
    let waits = Some(PooledStart::Waits);
    assert_eq!(
        tend(
            &unclaimed,
            &member("laptop"),
            (waits, Some(Priority::URGENT)),
            true
        ),
        Tending::Reprioritize(Priority::URGENT)
    );
}

#[test]
fn the_holder_retires_its_waiting_record_once_another_machine_claims_it() {
    let claimed = entry("laptop", Some("server"));
    let waits = Some(PooledStart::Waits);
    assert_eq!(
        tend(&claimed, &member("laptop"), (waits, None), true),
        Tending::Retire
    );
}

#[test]
fn the_holder_takes_an_unclaimed_task_out_once_its_space_or_launch_went() {
    let unclaimed = entry("laptop", None);
    assert_eq!(
        tend(&unclaimed, &member("laptop"), (None, None), true),
        Tending::Unpool
    );
    let waits = Some(PooledStart::Waits);
    assert_eq!(
        tend(&unclaimed, &member("laptop"), (waits, None), true),
        Tending::Nothing
    );
    // Another machine leaves the holder's task alone.
    assert_eq!(
        tend(&unclaimed, &member("server"), (None, None), true),
        Tending::Nothing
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
fn a_claimer_that_never_recorded_its_start_gives_it_back() {
    let claimed = entry("laptop", Some("server"));
    assert_eq!(
        tend(&claimed, &member("server"), (None, None), true),
        Tending::Unclaim
    );
    // One someone removed there leaves the pool.
    let removed = Some(PooledStart::Removed);
    assert_eq!(
        tend(&claimed, &member("server"), (removed, None), true),
        Tending::Unpool
    );
}

#[test]
fn a_holder_that_removed_a_claimed_start_withdraws_it_and_its_claimer_ends_it() {
    let claimed = entry("laptop", Some("server"));
    let removed = Some(PooledStart::Removed);
    assert_eq!(
        tend(&claimed, &member("laptop"), (removed, None), true),
        Tending::Withdraw
    );
    let withdrawn = PoolEntry {
        withdrawn: true,
        ..claimed
    };
    assert_eq!(
        tend(&withdrawn, &member("laptop"), (removed, None), true),
        Tending::Nothing
    );
    let preparing = Some(PooledStart::Preparing);
    assert_eq!(
        tend(&withdrawn, &member("server"), (preparing, None), true),
        Tending::End
    );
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
