use std::time::Duration;

use super::{CLAIM_STEP, claim_delay, job_claim_delay, waits_unplaced};
use crate::placement::{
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
        },
        machines,
    }
}

/// Settings that launch claude, with the modes `heavy` and `light`.
fn launches() -> Launches {
    let mode = |name: &str, worktree, weight| Mode {
        name: name.into(),
        worktree,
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
