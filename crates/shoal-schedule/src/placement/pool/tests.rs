use std::time::Duration;

use super::{
    Arbitration, Bid, CLAIM_STEP, arbitrate, claim_delay, job_claim_delay, scarcity, waits_unplaced,
};
use shoal_protocol::placement::{
    Placed, Placement, Reason,
    snapshot::{
        AgentStart, Capacity, Launches, Lifetime, Machine, Mode, Registered, Request, Snapshot,
        Weight,
    },
};

const ORIGIN: &str = "example.com/owner/repo";

fn snapshot(heavy: bool, lifetime: Lifetime, machines: Vec<Machine>) -> Snapshot {
    let mode = if heavy { "heavy" } else { "light" };
    Snapshot {
        request: Request {
            origin: Some(ORIGIN.into()),
            base: None,
            agent: Some(AgentStart {
                agent: Some("claude".into()),
                mode: Some(mode.into()),
                ..AgentStart::default()
            }),
            lifetime,
            caller: "laptop".into(),
            parent: None,
            skipped: Vec::new(),
            origin_elsewhere: false,
            caller_only: Vec::new(),
        },
        machines,
    }
}

/// Settings that launch claude, with the modes `heavy` and `light`.
fn launches() -> Launches {
    let mode = |name: &str, worktree, weight| Mode {
        name: name.into(),
        worktree,
        branch: true,
        repository: true,
        label: None,
        weight,
    };
    Launches {
        agents: vec!["claude".into()],
        default_agent: None,
        modes: vec![
            mode("heavy", true, Weight::Heavy),
            mode("light", false, Weight::Light),
        ],
    }
}

/// A machine with the repository and claude, `heavy_free` heavy slots free
/// and `heavy_waiting` heavy agents waiting.
fn machine(id: &str, heavy_free: u32, heavy_waiting: u32) -> Machine {
    Machine {
        id: id.into(),
        name: id.into(),
        always_on: true,
        capacity: Some(Capacity {
            repositories: vec![Registered {
                origin: ORIGIN.into(),
                launches: launches(),
                ..Registered::default()
            }],
            launches: launches(),
            heavy_free,
            heavy_waiting,
            light_free: true,
            ..Capacity::default()
        }),
        speed: None,
        exclusive: Default::default(),
    }
}

fn at_risk(mut machine: Machine) -> Machine {
    machine.capacity.as_mut().unwrap().at_risk = true;
    machine
}

fn paused(mut machine: Machine) -> Machine {
    machine.capacity.as_mut().unwrap().paused = Some(shoal_time::UnixTime::from_seconds(1));
    machine
}

#[test]
fn a_heavy_start_waits_unplaced_when_every_machine_is_full() {
    let full = vec![machine("server", 0, 0), machine("desk", 1, 1)];
    assert!(waits_unplaced(&snapshot(true, Lifetime::Lasting, full)));
}

#[test]
fn a_heavy_start_some_machine_admits_now_does_not_wait() {
    let one_free = vec![machine("server", 0, 0), machine("desk", 2, 1)];
    assert!(!waits_unplaced(&snapshot(
        true,
        Lifetime::Lasting,
        one_free
    )));
}

#[test]
fn a_light_start_never_waits_unplaced() {
    let full = vec![machine("server", 0, 0)];
    assert!(!waits_unplaced(&snapshot(false, Lifetime::Lasting, full)));
}

#[test]
fn a_paused_machine_with_room_leaves_a_heavy_start_waiting() {
    let full_or_paused = vec![machine("desk", 0, 0), paused(machine("server", 2, 0))];
    assert!(waits_unplaced(&snapshot(
        true,
        Lifetime::Lasting,
        full_or_paused
    )));
}

#[test]
fn a_start_no_machine_fits_stays_with_its_caller() {
    let only_paused = vec![paused(machine("server", 2, 0))];
    assert!(!waits_unplaced(&snapshot(
        true,
        Lifetime::Lasting,
        only_paused
    )));
}

#[test]
fn a_machine_at_risk_admits_only_disposable_work() {
    let risky = || vec![at_risk(machine("laptop", 1, 0))];
    assert!(waits_unplaced(&snapshot(true, Lifetime::Lasting, risky())));
    assert!(!waits_unplaced(&snapshot(
        true,
        Lifetime::Disposable,
        risky()
    )));
}

fn away(mut machine: Machine) -> Machine {
    machine.capacity.as_mut().unwrap().away = true;
    machine
}

/// A machine that lacks the task's repository.
fn elsewhere(id: &str) -> Machine {
    let mut machine = machine(id, 1, 0);
    machine.capacity.as_mut().unwrap().repositories.clear();
    machine
}

/// `machine` with `gib` GiB of memory free for new work.
fn with_memory(mut machine: Machine, gib: u64) -> Machine {
    machine.capacity.as_mut().unwrap().memory_free = Some(gib << 30);
    machine
}

fn bid(machine: &Machine) -> Bid {
    Bid {
        machine: machine.id.clone(),
        capacity: machine.capacity.clone().unwrap(),
        displaces: false,
    }
}

/// The bid of `machine`, which starts the task only by displacing running
/// work.
fn displacing(machine: &Machine) -> Bid {
    Bid {
        displaces: true,
        ..bid(machine)
    }
}

fn granted(machine: &str) -> Arbitration {
    Arbitration::Grant(machine.into())
}

#[test]
fn scarcity_counts_the_machines_that_registered_what_the_task_needs() {
    let machines = vec![
        machine("server", 0, 3),
        elsewhere("mac"),
        machine("desk", 1, 0),
    ];
    let request = snapshot(true, Lifetime::Lasting, Vec::new()).request;
    assert_eq!(scarcity(&request, &machines), 2);
}

#[test]
fn scarcity_counts_a_machine_that_admits_nothing_now() {
    let machines = vec![paused(machine("server", 1, 0)), away(machine("desk", 1, 0))];
    let request = snapshot(true, Lifetime::Lasting, Vec::new()).request;
    assert_eq!(scarcity(&request, &machines), 2);
}

#[test]
fn the_only_machine_that_fits_is_granted_at_once() {
    let mac = machine("mac", 0, 2);
    let snapshot = snapshot(true, Lifetime::Lasting, vec![mac.clone()]);
    assert_eq!(arbitrate(&snapshot, &[bid(&mac)], 1, false), granted("mac"));
}

#[test]
fn the_best_ranked_machine_is_granted_at_once() {
    let server = with_memory(machine("server", 2, 0), 8);
    let desk = with_memory(machine("desk", 1, 0), 2);
    let snapshot = snapshot(true, Lifetime::Lasting, vec![server.clone(), desk]);
    assert_eq!(
        arbitrate(&snapshot, &[bid(&server)], 2, false),
        granted("server")
    );
}

#[test]
fn a_bid_waits_for_a_better_ranked_machine_until_the_window_closes() {
    let server = with_memory(machine("server", 3, 0), 8);
    let desk = with_memory(machine("desk", 1, 0), 2);
    let mut laptop = with_memory(machine("laptop", 1, 0), 16);
    laptop.always_on = false;
    let machines = vec![server, desk.clone(), laptop.clone()];
    let snapshot = snapshot(true, Lifetime::Lasting, machines);
    let bids = [bid(&laptop), bid(&desk)];
    assert_eq!(arbitrate(&snapshot, &bids, 3, false), Arbitration::Wait);
    assert_eq!(arbitrate(&snapshot, &bids, 3, true), granted("desk"));
}

#[test]
fn a_bidder_starts_the_task_whatever_waits_there() {
    // Its own waiting work would rank it behind the desk, but the slot its
    // claim holds starts the task now.
    let server = with_memory(machine("server", 1, 4), 4);
    let desk = with_memory(machine("desk", 1, 0), 2);
    let snapshot = snapshot(true, Lifetime::Lasting, vec![server.clone(), desk]);
    let ranked = arbitrate(&snapshot, &[bid(&server)], 2, false);
    assert_eq!(ranked, granted("server"));
}

#[test]
fn a_bidder_in_free_room_is_granted_over_a_better_ranked_one_that_must_displace() {
    let server = with_memory(machine("server", 2, 0), 8);
    let desk = with_memory(machine("desk", 1, 0), 2);
    let snapshot = snapshot(true, Lifetime::Lasting, vec![server.clone(), desk.clone()]);
    let bids = [displacing(&server), bid(&desk)];
    assert_eq!(arbitrate(&snapshot, &bids, 2, false), granted("desk"));
}

#[test]
fn free_room_goes_ahead_of_the_preference_for_an_always_on_machine() {
    let desk = with_memory(machine("desk", 1, 0), 8);
    let mut laptop = with_memory(machine("laptop", 1, 0), 8);
    laptop.always_on = false;
    let snapshot = snapshot(true, Lifetime::Lasting, vec![desk.clone(), laptop.clone()]);
    let bids = [displacing(&desk), bid(&laptop)];
    assert_eq!(arbitrate(&snapshot, &bids, 2, true), granted("laptop"));
}

#[test]
fn a_bid_that_must_displace_waits_for_the_window_to_close() {
    // A machine yet to bid may still bid in free room.
    let server = with_memory(machine("server", 2, 0), 8);
    let desk = with_memory(machine("desk", 1, 0), 2);
    let snapshot = snapshot(true, Lifetime::Lasting, vec![server.clone(), desk]);
    let bids = [displacing(&server)];
    assert_eq!(arbitrate(&snapshot, &bids, 2, false), Arbitration::Wait);
    assert_eq!(arbitrate(&snapshot, &bids, 2, true), granted("server"));
}

#[test]
fn a_bid_that_must_displace_is_granted_at_once_when_every_machine_has_bid() {
    let server = with_memory(machine("server", 2, 0), 8);
    let desk = with_memory(machine("desk", 1, 0), 2);
    let snapshot = snapshot(true, Lifetime::Lasting, vec![server.clone(), desk.clone()]);
    let bids = [displacing(&server), displacing(&desk)];
    assert_eq!(arbitrate(&snapshot, &bids, 2, false), granted("server"));
}

#[test]
fn of_bids_that_must_displace_the_best_ranked_is_granted() {
    let server = with_memory(machine("server", 2, 0), 8);
    let desk = with_memory(machine("desk", 1, 0), 2);
    let snapshot = snapshot(true, Lifetime::Lasting, vec![server.clone(), desk.clone()]);
    let bids = [displacing(&desk), displacing(&server)];
    assert_eq!(arbitrate(&snapshot, &bids, 2, true), granted("server"));
}

#[test]
fn no_bid_grants_nothing() {
    let snapshot = snapshot(true, Lifetime::Lasting, vec![machine("server", 1, 0)]);
    assert_eq!(arbitrate(&snapshot, &[], 1, true), Arbitration::Wait);
}

fn ranked(machines: &[&str]) -> Placement {
    Placement {
        ranked: (machines.iter())
            .map(|machine| Placed {
                machine: (*machine).into(),
                reason: Reason::HeavySlot { memory_free: None },
            })
            .collect(),
        skipped: Vec::new(),
    }
}

#[test]
fn a_claim_waits_a_step_for_each_machine_ranked_ahead() {
    let placement = ranked(&["server", "desk", "laptop"]);
    assert_eq!(
        claim_delay(&placement, &"server".into()),
        Some(Duration::ZERO)
    );
    assert_eq!(
        claim_delay(&placement, &"laptop".into()),
        Some(CLAIM_STEP * 2)
    );
}

#[test]
fn a_machine_placement_does_not_rank_may_not_claim() {
    assert_eq!(claim_delay(&ranked(&["server"]), &"desk".into()), None);
}

#[test]
fn a_machine_placement_does_not_rank_claims_a_job_after_every_ranked_one() {
    let placement = ranked(&["server", "desk"]);
    assert_eq!(job_claim_delay(&placement, &"desk".into()), CLAIM_STEP);
    assert_eq!(
        job_claim_delay(&placement, &"laptop".into()),
        CLAIM_STEP * 2
    );
}
