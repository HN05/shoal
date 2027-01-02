use shoal_protocol::repository::OriginKey;
use std::time::Duration;

use super::{Arbitration, Bid, WINDOW, arbitrate, arbitrate_job, pools, scarcity};
use shoal_protocol::placement::{
    Policy,
    snapshot::{
        AgentStart, Capacity, Launches, Lifetime, Machine, Mode, Registered, Request, SeedDelay,
        Snapshot, Weight,
    },
};

const ORIGIN: &str = "example.com/owner/repo";

fn snapshot(heavy: bool, lifetime: Lifetime, machines: Vec<Machine>) -> Snapshot {
    let mode = if heavy { "heavy" } else { "light" };
    Snapshot {
        request: Request {
            origin: Some(OriginKey::of(ORIGIN)),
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

fn launches() -> Launches {
    let mode = |name: &str, worktree, weight| Mode {
        name: name.into(),
        worktree,
        branch: true,
        repository: true,
        label: None,
        weight,
        without_outputs: false,
    };
    Launches {
        agents: vec!["claude".into()],
        default_agent: None,
        modes: vec![
            mode("heavy", true, Weight::Heavy),
            mode("light", false, Weight::Light),
            Mode {
                without_outputs: true,
                ..mode("reading", true, Weight::Heavy)
            },
        ],
    }
}

fn machine(id: &str, heavy_free: u32, heavy_waiting: u32) -> Machine {
    Machine {
        id: id.into(),
        name: id.into(),
        always_on: true,
        capacity: Some(Capacity {
            repositories: vec![Registered {
                origin: OriginKey::of(ORIGIN),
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

fn paused(mut machine: Machine) -> Machine {
    machine.capacity.as_mut().unwrap().paused = Some(shoal_time::UnixTime::from_seconds(1));
    machine
}

#[test]
fn a_heavy_start_waits_unplaced_whatever_room_a_machine_has() {
    let full = vec![machine("server", 0, 0), machine("desk", 1, 1)];
    assert!(pools(&snapshot(true, Lifetime::Lasting, full)));
    let one_free = vec![machine("server", 0, 0), machine("desk", 2, 1)];
    assert!(pools(&snapshot(true, Lifetime::Lasting, one_free)));
}

#[test]
fn a_heavy_start_only_one_machine_fits_waits_unplaced() {
    let lone = vec![machine("server", 2, 0), elsewhere("desk")];
    assert!(pools(&snapshot(true, Lifetime::Lasting, lone)));
}

#[test]
fn a_light_start_never_waits_unplaced() {
    let full = vec![machine("server", 0, 0)];
    assert!(!pools(&snapshot(false, Lifetime::Lasting, full)));
}

#[test]
fn a_start_no_machine_fits_stays_with_its_caller() {
    let only_paused = vec![paused(machine("server", 2, 0))];
    assert!(!pools(&snapshot(true, Lifetime::Lasting, only_paused)));
}

fn away(mut machine: Machine) -> Machine {
    machine.capacity.as_mut().unwrap().away = true;
    machine
}

fn elsewhere(id: &str) -> Machine {
    let mut machine = machine(id, 1, 0);
    machine.capacity.as_mut().unwrap().repositories.clear();
    machine
}

fn with_memory(mut machine: Machine, gib: u64) -> Machine {
    machine.capacity.as_mut().unwrap().memory_free = Some(gib << 30);
    machine
}

fn bid(machine: &Machine) -> Bid {
    Bid {
        machine: machine.id.clone(),
        capacity: machine.capacity.clone().unwrap(),
        seed_delay: (machine.capacity.as_ref())
            .and_then(|capacity| capacity.registered(&OriginKey::of(ORIGIN)))
            .and_then(|registered| registered.seed_delay),
    }
}

fn granted(machine: &str) -> Arbitration {
    Arbitration::Grant(machine.into())
}

/// How long after the first bid the hub arbitrates while the window is open,
/// and once it has closed.
const OPEN: Duration = Duration::ZERO;
const CLOSED: Duration = WINDOW;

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
    assert_eq!(arbitrate(&snapshot, &[bid(&mac)], 1, OPEN), granted("mac"));
}

#[test]
fn the_best_ranked_machine_is_granted_at_once() {
    let server = with_memory(machine("server", 2, 0), 8);
    let desk = with_memory(machine("desk", 1, 0), 2);
    let snapshot = snapshot(true, Lifetime::Lasting, vec![server.clone(), desk]);
    assert_eq!(
        arbitrate(&snapshot, &[bid(&server)], 2, OPEN),
        granted("server")
    );
}

#[test]
fn a_bid_waits_for_a_better_ranked_machine_until_the_window_closes() {
    let server = with_memory(machine("server", 3, 0), 8);
    let desk = with_memory(machine("desk", 1, 0), 2);
    let machines = vec![server, desk.clone()];
    let snapshot = snapshot(true, Lifetime::Lasting, machines);
    let bids = [bid(&desk)];
    assert_eq!(arbitrate(&snapshot, &bids, 3, OPEN), Arbitration::Wait);
    assert_eq!(arbitrate(&snapshot, &bids, 3, CLOSED), granted("desk"));
}

#[test]
fn a_bidder_starts_the_task_whatever_waits_there() {
    // Its own waiting work would rank it behind the desk, but the slot its
    // claim holds starts the task now.
    let server = with_memory(machine("server", 1, 4), 4);
    let desk = with_memory(machine("desk", 1, 0), 2);
    let snapshot = snapshot(true, Lifetime::Lasting, vec![server.clone(), desk]);
    let ranked = arbitrate(&snapshot, &[bid(&server)], 2, OPEN);
    assert_eq!(ranked, granted("server"));
}

#[test]
fn no_bid_grants_nothing() {
    let snapshot = snapshot(true, Lifetime::Lasting, vec![machine("server", 1, 0)]);
    for (elapsed, left) in [(OPEN, Arbitration::Wait), (CLOSED, Arbitration::Leave)] {
        assert_eq!(arbitrate(&snapshot, &[], 1, elapsed), left);
        let job = arbitrate_job(&snapshot, &[], (1, elapsed), Policy::Balanced);
        assert_eq!(job, left);
    }
}

fn job(machines: Vec<Machine>) -> Snapshot {
    let mut snapshot = snapshot(true, Lifetime::Disposable, machines);
    snapshot.request.agent = None;
    snapshot
}

#[test]
fn a_job_the_only_fitting_machine_bids_for_is_granted_at_once() {
    let mac = machine("mac", 0, 2);
    let snapshot = job(vec![mac.clone(), machine("server", 2, 0)]);
    let open = (1, OPEN);
    assert_eq!(
        arbitrate_job(&snapshot, &[bid(&mac)], open, Policy::Balanced),
        granted("mac")
    );
}

#[test]
fn a_job_several_machines_fit_is_granted_once_the_window_closes() {
    // The server ranks first for a start, but the hub judges no job room
    // of a machine that has yet to bid.
    let server = with_memory(machine("server", 3, 0), 16);
    let desk = with_memory(machine("desk", 1, 0), 2);
    let snapshot = job(vec![server.clone(), desk.clone()]);
    let bids = [bid(&server)];
    let policy = Policy::Balanced;
    assert_eq!(
        arbitrate_job(&snapshot, &bids, (2, OPEN), policy),
        Arbitration::Wait
    );
    assert_eq!(
        arbitrate_job(&snapshot, &bids, (2, CLOSED), policy),
        granted("server")
    );
}

#[test]
fn a_job_is_granted_at_once_when_every_machine_that_fits_has_bid() {
    let server = with_memory(machine("server", 3, 0), 16);
    let desk = with_memory(machine("desk", 1, 0), 2);
    let snapshot = job(vec![server.clone(), desk.clone()]);
    let bids = [bid(&desk), bid(&server)];
    let open = (2, OPEN);
    assert_eq!(
        arbitrate_job(&snapshot, &bids, open, Policy::Balanced),
        granted("server")
    );
}

#[test]
fn a_job_goes_to_an_intermittent_bidder_first() {
    let server = with_memory(machine("server", 3, 0), 16);
    let mut laptop = with_memory(machine("laptop", 1, 0), 2);
    laptop.always_on = false;
    let snapshot = job(vec![server.clone(), laptop.clone()]);
    let closed = (2, CLOSED);
    let policy = Policy::Balanced;
    let intermittent = [bid(&server), bid(&laptop)];
    assert_eq!(
        arbitrate_job(&snapshot, &intermittent, closed, policy),
        granted("laptop")
    );
}

#[test]
fn under_local_placement_the_first_bid_for_a_job_wins_at_once() {
    let server = with_memory(machine("server", 3, 0), 16);
    let desk = with_memory(machine("desk", 1, 0), 2);
    let snapshot = job(vec![server.clone(), desk.clone()]);
    let bids = [bid(&desk), bid(&server)];
    assert_eq!(
        arbitrate_job(&snapshot, &bids, (2, OPEN), Policy::Local),
        granted("desk")
    );
}

fn at_risk(mut machine: Machine) -> Machine {
    machine.capacity.as_mut().unwrap().at_risk = true;
    machine
}

/// The bid of `machine` with the room its queue reports, which says
/// nothing of what it registers or whether it is at risk.
fn queue_bid(machine: &Machine) -> Bid {
    let mut bid = bid(machine);
    bid.capacity.repositories.clear();
    bid.capacity.launches = Launches::default();
    bid
}

#[test]
fn bidders_rank_by_what_they_last_registered() {
    let server = with_memory(machine("server", 3, 0), 16);
    let mut laptop = with_memory(machine("laptop", 1, 0), 2);
    laptop.always_on = false;
    let jobs = job(vec![server.clone(), laptop.clone()]);
    let bids = [queue_bid(&server), queue_bid(&laptop)];
    assert_eq!(
        arbitrate_job(&jobs, &bids, (2, CLOSED), Policy::Balanced),
        granted("laptop")
    );
    // Lasting work goes to no machine at risk, which its bid does not say.
    let (server, desk) = (at_risk(server), with_memory(machine("desk", 1, 0), 2));
    let start = snapshot(true, Lifetime::Lasting, vec![server.clone(), desk.clone()]);
    let bids = [queue_bid(&server), queue_bid(&desk)];
    assert_eq!(arbitrate(&start, &bids, 2, CLOSED), granted("desk"));
}

fn seeded(mut machine: Machine, seconds: u64) -> Machine {
    let delay = SeedDelay::new(Duration::from_secs(seconds));
    machine.capacity.as_mut().unwrap().repositories[0].seed_delay = Some(delay);
    machine
}

/// The machines of the bids seen in the wild: the laptop, whose seed is
/// warmer, reports room but may never bid.
fn warmer_laptop() -> [Machine; 2] {
    [
        seeded(machine("desktop", 1, 0), 1933),
        seeded(machine("laptop", 1, 0), 1219),
    ]
}

const LAST_OPEN: Duration = Duration::from_millis(1999);

#[test]
fn a_warmer_machine_that_never_bids_holds_no_start_past_the_window() {
    let [desktop, laptop] = warmer_laptop();
    let machines = vec![desktop.clone(), laptop.clone()];
    let start = snapshot(true, Lifetime::Lasting, machines);
    let bids = [bid(&desktop)];
    assert_eq!(arbitrate(&start, &bids, 2, LAST_OPEN), Arbitration::Wait);
    assert_eq!(arbitrate(&start, &bids, 2, CLOSED), granted("desktop"));
    let bids = [bid(&desktop), bid(&laptop)];
    assert_eq!(arbitrate(&start, &bids, 2, LAST_OPEN), granted("laptop"));
}

#[test]
fn a_warmer_machine_that_never_bids_holds_no_job_past_the_window() {
    let [desktop, laptop] = warmer_laptop();
    let jobs = job(vec![desktop.clone(), laptop.clone()]);
    let policy = Policy::Balanced;
    let bids = [bid(&desktop)];
    let open = (3, LAST_OPEN);
    assert_eq!(arbitrate_job(&jobs, &bids, open, policy), Arbitration::Wait);
    let closed = (3, CLOSED);
    let won = arbitrate_job(&jobs, &bids, closed, policy);
    assert_eq!(won, granted("desktop"));
    let bids = [bid(&desktop), bid(&laptop)];
    let won = arbitrate_job(&jobs, &bids, closed, policy);
    assert_eq!(won, granted("laptop"));
}

#[test]
fn a_bidder_ranks_by_the_seed_delay_it_bid_with() {
    let (fell_behind, caught_up) = (
        seeded(machine("fell", 1, 0), 0),
        seeded(machine("caught", 1, 0), 600),
    );
    let start = snapshot(
        true,
        Lifetime::Lasting,
        vec![fell_behind.clone(), caught_up.clone()],
    );
    let bids = [
        Bid {
            seed_delay: Some(SeedDelay::new(Duration::from_secs(600))),
            ..bid(&fell_behind)
        },
        Bid {
            seed_delay: Some(SeedDelay::CURRENT),
            ..bid(&caught_up)
        },
    ];
    assert_eq!(arbitrate(&start, &bids, 2, OPEN), granted("caught"));
}

#[test]
fn a_bid_of_a_machine_that_left_counts_for_nothing() {
    let gone = with_memory(machine("gone", 1, 0), 4);
    let desk = with_memory(machine("desk", 1, 0), 2);
    let start = snapshot(true, Lifetime::Lasting, vec![desk.clone()]);
    let bids = [bid(&gone), bid(&desk)];
    assert_eq!(arbitrate(&start, &bids, 2, CLOSED), granted("desk"));
    let jobs = job(vec![desk.clone()]);
    let closed = (2, CLOSED);
    assert_eq!(
        arbitrate_job(&jobs, &bids, closed, Policy::Balanced),
        granted("desk")
    );
    let left = arbitrate(&start, &[bid(&gone)], 2, CLOSED);
    assert_eq!(left, Arbitration::Leave);
}

#[test]
fn the_only_machine_left_is_granted_over_a_bid_of_one_that_left() {
    let gone = machine("gone", 1, 0);
    let desk = machine("desk", 1, 0);
    let start = snapshot(true, Lifetime::Lasting, vec![desk.clone()]);
    let bids = [bid(&gone), bid(&desk)];
    assert_eq!(arbitrate(&start, &bids, 1, OPEN), granted("desk"));
    let jobs = job(vec![desk.clone()]);
    let open = (1, OPEN);
    assert_eq!(
        arbitrate_job(&jobs, &bids, open, Policy::Balanced),
        granted("desk")
    );
    let local = arbitrate_job(&jobs, &bids, open, Policy::Local);
    assert_eq!(local, granted("desk"));
}
