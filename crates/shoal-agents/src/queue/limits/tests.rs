use super::*;
use crate::queue::target::Giving;
use crate::queue::timeline::{End, Running};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{priority::Priority, rank::Tier, time::UnixTime};

const GIB: u64 = 1 << 30;

/// The footprint of a build expected to use `bytes`, without a margin.
fn certain(bytes: u64) -> capacity::Footprint {
    capacity::Footprint {
        whole: bytes,
        central: bytes,
    }
}

/// No reading of the machine's memory.
fn unread() -> HeldBy {
    HeldBy::Reading {
        reading: crate::model::MissingReading::Memory,
    }
}

/// Room for `memory` bytes, where a build without an estimate counts at
/// 2 GiB.
fn free(memory: u64) -> capacity::Room {
    capacity::Room::Free {
        memory,
        deficit: 0,
        unestimated: 2 * GIB,
    }
}

/// Limits where the readings leave `measured` for jobs and commands, and
/// let an agent start unless they hold every start.
fn dynamic(measured: capacity::Room) -> Limits {
    let agent = match &measured {
        capacity::Room::Held(held) => capacity::AgentRoom::Held(held.clone()),
        _ => capacity::AgentRoom::Open,
    };
    Limits::new(agent, measured)
}

fn command(id: &str, expected: u64) -> Waiting {
    Waiting {
        work: Work::Measured {
            expected: Some(expected),
            footprint: Some(certain(expected)),
            runs_for: None,
            after_stop: false,
        },
        ..job(id, 0)
    }
}

fn job(id: &str, memory: u64) -> Waiting {
    Waiting {
        id: id.into(),
        repository: Some("a".into()),
        work: Work::Job {
            cost: capacity::JobCost::counted_at(memory),
        },
        light: false,
        band: band(Priority::default(), Tier::New),
    }
}

/// A command whose estimate is unknown.
fn unestimated(id: &str) -> Waiting {
    Waiting {
        work: Work::Measured {
            expected: None,
            footprint: None,
            runs_for: None,
            after_stop: false,
        },
        ..job(id, 0)
    }
}

fn band(priority: Priority, tier: Tier) -> Band {
    Band::Ranked { priority, tier }
}

/// The entries a pass admits beside the slots of `occupied` repositories.
fn admit(
    occupied: &[RepositoryId],
    waiting: &[Waiting],
    limits: &Limits,
    recovered: bool,
) -> Vec<QueueEntryId> {
    let occupied: Vec<_> = occupied.iter().cloned().map(Some).collect();
    super::admit(&occupied, waiting, limits, recovered).admitted
}

/// What holds back each entry a pass passes over, by entry ID.
fn held(occupied: &[&str], waiting: &[Waiting], limits: &Limits) -> Vec<(String, HeldBy)> {
    let occupied: Vec<_> = occupied.iter().map(|id| Some((*id).into())).collect();
    let mut held: Vec<_> = super::admit(&occupied, waiting, limits, false)
        .held
        .into_iter()
        .map(|(id, held)| (id.to_string(), held))
        .collect();
    held.sort_by(|a, b| a.0.cmp(&b.0));
    held
}

/// The counts `global` and `repositories`, where measured memory leaves
/// ample room.
fn limits(global: Option<u32>, repositories: &[(&str, Option<u32>)]) -> Limits {
    Limits {
        global,
        repositories: repositories
            .iter()
            .map(|(id, limit)| ((*id).into(), *limit))
            .collect(),
        ..dynamic(free(100 * GIB))
    }
}

fn waiting(entries: &[(&str, &str)]) -> Vec<Waiting> {
    entries
        .iter()
        .map(|(id, repository)| Waiting {
            id: id.to_string().into(),
            repository: Some((*repository).into()),
            work: if id.starts_with('r') {
                Work::Restore {
                    holds_slot: true,
                    wake: Wake::Recovery { keeps_slot: true },
                }
            } else {
                Work::Launch { at_once: false }
            },
            light: id.starts_with('l'),
            band: band(Priority::default(), Tier::New),
        })
        .collect()
}

#[test]
fn a_count_passes_over_full_repositories_and_a_pass_starts_one_agent() {
    let queue = waiting(&[("a1", "a"), ("a2", "a"), ("b1", "b"), ("b2", "b")]);
    // Repository a may run one agent and already does; b has no limit of its own.
    let limits = limits(Some(3), &[("a", Some(1)), ("b", None)]);
    assert_eq!(admit(&["a".into()], &queue, &limits, false), ["b1"]);
    // A full machine admits nothing, whatever the repositories allow.
    assert!(admit(&vec![RepositoryId::from("b"); 3], &queue, &limits, false).is_empty());
    // Without a count, a pass starts one, whatever the slots in use.
    assert_eq!(
        admit(
            &vec![RepositoryId::from("b"); 9],
            &queue,
            &dynamic(free(10 * GIB)),
            false
        ),
        ["a1"]
    );
}

#[test]
fn zero_limits_start_only_light_agents() {
    let mut queue = waiting(&[("a1", "a"), ("l1", "a")]);
    queue.push(job("j1", GIB));
    let none = Limits {
        jobs: JobLimits {
            fixed: Some(0),
            ..JobLimits::default()
        },
        ..limits(Some(0), &[])
    };
    assert_eq!(admit(&[], &queue, &none, false), ["l1"]);
    assert!(!room_for_a_job(&[], &none));
}

/// The launches a pass finds it can never start, by entry ID.
fn unadmittable(waiting: &[Waiting], limits: &Limits) -> Vec<(String, Unadmittable)> {
    (super::admit(&[], waiting, limits, true)
        .unadmittable
        .into_iter())
    .map(|(id, never)| (id.to_string(), never))
    .collect()
}

#[test]
fn a_machine_without_heavy_agents_never_admits_a_heavy_launch() {
    // Restores are named r…, light launches l….
    let queue = waiting(&[("a1", "a"), ("l1", "a"), ("ra", "a")]);
    assert_eq!(
        unadmittable(&queue, &limits(Some(0), &[])),
        [("a1".to_owned(), Unadmittable::NoHeavyAgents)]
    );
}

#[test]
fn a_launch_that_starts_at_once_is_never_unadmittable() {
    let at_once = Waiting {
        work: Work::Launch { at_once: true },
        ..waiting(&[("a1", "a")]).remove(0)
    };
    assert!(unadmittable(&[at_once], &limits(Some(0), &[])).is_empty());
}

#[test]
fn a_launch_that_waits_for_room_is_never_unadmittable() {
    let queue = waiting(&[("a1", "a"), ("a2", "a")]);
    // A full machine, a full repository and low disk all free up.
    let full = limits(Some(1), &[("a", Some(1))]);
    let held = super::admit(&[Some("a".into())], &queue, &full, false);
    assert!(held.unadmittable.is_empty(), "{:?}", held.unadmittable);
    let low_disk = dynamic(capacity::Room::Held(HeldBy::Disk));
    assert!(unadmittable(&queue, &low_disk).is_empty());
}

#[test]
fn jobs_count_only_against_their_own_limits_and_share_the_pass_start() {
    let mut queue = waiting(&[("a1", "a")]);
    queue.insert(0, job("j1", 4 * GIB));
    queue.push(job("j2", 4 * GIB));
    // A full agent limit holds back agents, not jobs; max_jobs holds jobs.
    let fixed = Limits {
        jobs: JobLimits {
            running: 1,
            fixed: Some(2),
            cpu: None,
        },
        ..limits(Some(1), &[])
    };
    assert_eq!(admit(&["a".into()], &queue, &fixed, false), ["j1"]);
    // Measured memory starts one entry a pass, a job or an agent, where it
    // fits.
    assert_eq!(admit(&[], &queue, &dynamic(free(5 * GIB)), false), ["j1"]);
    // A job too big for the room keeps its place, and the agent behind it
    // starts.
    assert_eq!(admit(&[], &queue, &dynamic(free(3 * GIB)), false), ["a1"]);
    // An agent that started takes the pass's start from the job behind it.
    let agent_first = [queue[1].clone(), queue[0].clone()];
    assert_eq!(
        admit(&[], &agent_first, &dynamic(free(10 * GIB)), false),
        ["a1"]
    );
}

#[test]
fn counts_start_one_entry_a_pass_as_memory_does() {
    let job = job("j1", GIB);
    let agent = waiting(&[("a1", "a")]).remove(0);
    let counts = Limits {
        jobs: JobLimits {
            fixed: Some(2),
            ..JobLimits::default()
        },
        ..limits(Some(5), &[])
    };
    let agent_first = [agent.clone(), job.clone()];
    assert_eq!(admit(&[], &agent_first, &counts, false), ["a1"]);
    let job_first = [job, agent];
    assert_eq!(admit(&[], &job_first, &counts, false), ["j1"]);
}

#[test]
fn an_unpaced_pass_starts_each_agent_and_each_build_whose_memory_is_left() {
    let unpaced = |room| Limits {
        global: Some(5),
        paced: false,
        ..dynamic(room)
    };
    let queue = [
        waiting(&[("a1", "a")]).remove(0),
        job("j1", 4 * GIB),
        command("build", 2 * GIB),
        waiting(&[("a2", "a")]).remove(0),
    ];
    // Each build takes its memory from what is left: 4 of 6 GiB leaves too
    // little for the command. The agents take none.
    assert_eq!(
        admit(&[], &queue, &unpaced(free(6 * GIB)), false),
        ["a1", "j1", "a2"]
    );
    assert_eq!(
        admit(&[], &queue, &unpaced(free(20 * GIB)), false),
        ["a1", "j1", "build", "a2"]
    );
}

#[test]
fn an_unpaced_pass_starts_one_job_while_the_cpu_decides_the_next() {
    let idle_cpu = |fixed| Limits {
        paced: false,
        jobs: JobLimits {
            running: 0,
            fixed,
            cpu: fixed.is_none().then_some(capacity::Cpu {
                busy: Some(10.0),
                level: 95,
            }),
        },
        ..dynamic(free(100 * GIB))
    };
    let queue = [job("j1", GIB), job("j2", GIB)];
    assert_eq!(admit(&[], &queue, &idle_cpu(None), false), ["j1"]);
    // A count reads no CPU, so it starts each job it allows.
    assert_eq!(admit(&[], &queue, &idle_cpu(Some(2)), false), ["j1", "j2"]);
}

#[test]
fn the_forge_is_read_while_any_room_is_left_for_a_job() {
    // Agents have no room; a job's room is that of commands.
    let room = |room| Limits::new(capacity::AgentRoom::Staggered, room);
    // Any room fits a job whose runs used less.
    assert!(room_for_a_job(&[], &room(free(1))));
    assert!(!room_for_a_job(&[], &room(free(0))));
    assert!(!room_for_a_job(
        &[],
        &room(capacity::Room::Held(HeldBy::Disk))
    ));
    let full = Limits {
        jobs: JobLimits {
            running: 2,
            fixed: Some(2),
            cpu: None,
        },
        ..dynamic(free(10 * GIB))
    };
    assert!(!room_for_a_job(&[], &full));
}

#[test]
fn restores_take_back_their_own_slot_under_counts() {
    // Restores are named r…; each one's stopped agent holds a slot in `occupied`.
    let queue = waiting(&[("a1", "a"), ("ra", "a"), ("b1", "b")]);
    let occupied = |repositories: &[&str]| -> Vec<RepositoryId> {
        repositories.iter().map(|id| (*id).into()).collect()
    };
    // The machine is full: the launch waits and the restore takes its slot back.
    let full = limits(Some(3), &[("a", Some(2))]);
    assert_eq!(
        admit(&occupied(&["a", "a", "b"]), &queue, &full, true),
        ["ra"]
    );
    // A lowered machine limit holds the restore until running agents leave.
    let lowered = limits(Some(2), &[]);
    assert!(admit(&occupied(&["a", "b", "b"]), &queue, &lowered, true).is_empty());
    assert_eq!(
        admit(&occupied(&["a", "b"]), &queue, &lowered, true),
        ["ra"]
    );
    // So does a lowered repository limit, which holds back only its own entries.
    let lowered = limits(Some(4), &[("a", Some(1))]);
    assert_eq!(
        admit(&occupied(&["a", "a"]), &queue, &lowered, true),
        ["b1"]
    );
}

#[test]
fn restores_wait_for_healthy_readings_without_holding_back_later_entries() {
    let mut queue = waiting(&[("ra", "a"), ("rb", "b"), ("b1", "b")]);
    let occupied = vec!["a".into(), "b".into()];
    let unlimited = limits(None, &[]);
    // Without healthy readings the restores keep their place and the
    // launch behind them starts.
    assert_eq!(admit(&occupied, &queue, &unlimited, false), ["b1"]);
    // A healthy interval restores the first.
    assert_eq!(admit(&occupied, &queue, &unlimited, true), ["ra"]);
    // A restore takes back the slot its agent kept, so a full machine
    // restores it; one whose agent kept none, as one the daemon starts,
    // waits for a free slot and leaves the healthy interval to the next.
    let full = limits(Some(3), &[]);
    let full_machine = vec!["a".into(), "b".into(), "b".into()];
    assert_eq!(admit(&full_machine, &queue, &full, true), ["ra"]);
    queue[0].work = Work::Restore {
        holds_slot: false,
        wake: Wake::Recovery { keeps_slot: true },
    };
    assert_eq!(admit(&full_machine, &queue, &full, true), ["rb"]);
    // It starts whatever memory is left.
    assert_eq!(
        admit(&occupied, &queue[1..], &dynamic(free(0)), true),
        ["rb"]
    );
}

#[test]
fn stopped_oneshot_runs_restart_one_per_healthy_interval() {
    let mut queue = waiting(&[("o1", "a"), ("o2", "a"), ("a1", "a")]);
    for entry in &mut queue[..2] {
        entry.work = Work::OneShot { after_stop: true };
    }
    let fixed = limits(Some(5), &[]);
    // Without healthy readings both wait; the launch behind them starts.
    assert_eq!(admit(&[], &queue, &fixed, false), ["a1"]);
    // One healthy interval restarts one of them, under a count too.
    assert_eq!(admit(&[], &queue, &fixed, true), ["o1"]);
    // A run nothing stopped needs no healthy readings.
    queue[1].work = Work::OneShot { after_stop: false };
    assert_eq!(admit(&[], &queue, &fixed, false), ["o2"]);
}

#[test]
fn restores_between_turns_wait_only_for_an_update_and_a_free_slot() {
    let mut queue = waiting(&[("ra", "a"), ("a1", "a")]);
    let update = |due| Work::Restore {
        holds_slot: false,
        wake: Wake::Update { due },
    };
    queue[0].work = update(false);
    let occupied = vec!["b".into()];
    let unlimited = limits(None, &[]);
    // Without an update the restore holds back nothing behind it.
    assert_eq!(admit(&occupied, &queue, &unlimited, true), ["a1"]);
    // An update starts it without healthy readings.
    queue[0].work = update(true);
    assert_eq!(admit(&occupied, &queue, &unlimited, false), ["ra"]);
    // Its agent holds no slot, so it needs a free one as a launch does.
    let full = limits(Some(2), &[]);
    assert_eq!(admit(&occupied, &queue, &full, false), ["ra"]);
    assert!(admit(&vec![RepositoryId::from("b"); 2], &queue, &full, false).is_empty());
}

#[test]
fn each_entry_passed_over_names_what_holds_it() {
    let held_by = |entries: &[(&str, HeldBy)]| -> Vec<(String, HeldBy)> {
        entries
            .iter()
            .map(|(id, held)| (id.to_string(), held.clone()))
            .collect()
    };
    // Counts: the repository's, then the machine's once it fills.
    let queue = waiting(&[("a1", "a"), ("b1", "b"), ("b2", "b")]);
    let fixed = limits(Some(2), &[("a", Some(1))]);
    assert_eq!(
        held(&["a"], &queue, &fixed),
        held_by(&[
            ("a1", HeldBy::RepositoryLimit),
            ("b2", HeldBy::MaxHeavyAgents)
        ])
    );
    // A full max_jobs holds every job.
    let jobs = [job("j1", GIB)];
    let full = Limits {
        jobs: JobLimits {
            running: 1,
            fixed: Some(1),
            cpu: None,
        },
        ..limits(None, &[])
    };
    assert_eq!(held(&[], &jobs, &full), held_by(&[("j1", HeldBy::MaxJobs)]));
    // Low disk beside a count holds them as disk.
    let low_disk = Limits {
        jobs: JobLimits {
            running: 1,
            fixed: Some(2),
            cpu: None,
        },
        ..dynamic(capacity::Room::Held(HeldBy::Disk))
    };
    let mut queue = waiting(&[("a1", "a")]);
    queue.insert(0, job("j1", 4 * GIB));
    assert_eq!(
        held(&["b"], &queue, &low_disk),
        held_by(&[("a1", HeldBy::Disk), ("j1", HeldBy::Disk)])
    );
    // Measured memory names what the job needs and what is left, and the
    // agent behind it starts.
    let booked = HeldBy::Booked {
        needed: 4 * GIB,
        left: GIB,
        whole_machine: false,
        at: None,
    };
    assert_eq!(
        held(&[], &queue, &dynamic(free(GIB))),
        held_by(&[("j1", booked)])
    );
    // An entry behind the pass's one start is held by nothing to report.
    assert!(held(&[], &queue, &dynamic(free(10 * GIB))).is_empty());
    let reading = capacity::Room::Held(unread());
    assert_eq!(
        held(&[], &queue, &dynamic(reading)),
        held_by(&[("a1", unread()), ("j1", unread())])
    );
    // Beside a running job, a busy CPU or none read holds a job, but no
    // agent; with none running, a job starts whatever the CPU reads.
    let cpu = |running, busy| Limits {
        jobs: JobLimits {
            running,
            cpu: Some(capacity::Cpu { busy, level: 95 }),
            ..dynamic(free(10 * GIB)).jobs
        },
        ..dynamic(free(10 * GIB))
    };
    let cpu_held = HeldBy::Cpu {
        busy: 97,
        level: 95,
    };
    assert_eq!(admit(&[], &queue, &cpu(1, Some(97.5)), false), ["a1"]);
    assert_eq!(
        held(&[], &queue, &cpu(1, Some(97.5))),
        held_by(&[("j1", cpu_held)])
    );
    assert_eq!(
        held(&[], &queue, &cpu(1, None)),
        held_by(&[(
            "j1",
            HeldBy::Reading {
                reading: crate::model::MissingReading::Cpu,
            }
        )])
    );
    assert_eq!(admit(&[], &queue, &cpu(1, Some(90.0)), false), ["j1"]);
    assert_eq!(admit(&[], &queue, &cpu(0, Some(100.0)), false), ["j1"]);
}

#[test]
fn a_light_agent_starts_beside_full_limits_and_takes_no_slot() {
    let queue = waiting(&[("light", "a"), ("a1", "a"), ("lighter", "a")]);
    let limits = limits(Some(1), &[("a", None)]);
    let admitted = admit(&["a".into()], &queue, &limits, false);
    assert_eq!(admitted, [QueueEntryId::from("light"), "lighter".into()]);
}

#[test]
fn a_light_agent_waits_out_critical_readings_and_low_disk_but_no_stagger() {
    let queue = waiting(&[("light", "a")]);
    let admitted = |room| {
        let limits = Limits {
            room,
            ..limits(None, &[])
        };
        !admit(&["a".into()], &queue, &limits, false).is_empty()
    };
    assert!(admitted(capacity::AgentRoom::Staggered));
    assert!(admitted(capacity::AgentRoom::OneOnly));
    for held in [unread(), HeldBy::Pressure, HeldBy::Disk] {
        let room = capacity::AgentRoom::Held(held.clone());
        assert!(!admitted(room), "{held:?}");
    }
}

#[test]
fn a_oneshot_run_holds_no_slot_and_waits_for_low_disk_but_no_memory() {
    let review = [Waiting {
        id: "review".into(),
        repository: Some("a".into()),
        work: Work::OneShot { after_stop: false },
        light: false,
        band: band(Priority::default(), Tier::New),
    }];
    let admitted = |limits: &Limits| !admit(&["a".into()], &review, limits, false).is_empty();
    // The machine's and the repository's one slot is taken.
    assert!(admitted(&limits(Some(1), &[("a", Some(1))])));
    assert!(admitted(&dynamic(free(0))));
    assert!(!admitted(&dynamic(capacity::Room::Held(HeldBy::Disk))));
}

/// Limits where measured memory leaves 1 GiB for jobs and commands
/// alike.
fn one_gib_left() -> Limits {
    dynamic(free(GIB))
}

/// Limits where measured memory leaves 1 GiB for jobs and commands
/// alike, beside `givers`, which the target set's budget counts.
fn one_gib_beside(givers: Vec<Giver>) -> Limits {
    Limits {
        givers,
        budget: Some(capacity::Budget {
            free: GIB,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only: 0,
        }),
        ..one_gib_left()
    }
}

fn ranked(mut entry: Waiting, priority: Priority, tier: Tier) -> Waiting {
    entry.band = band(priority, tier);
    entry
}

/// The work of the givers `pass` displaced.
fn displaced(pass: &Admission) -> Vec<Giving> {
    pass.displaced
        .iter()
        .map(|giver| giver.work.clone())
        .collect()
}

fn command_giver(id: &str, band: Band, cost: u64) -> Giver {
    Giver::new(Giving::Run(id.into()), band, cost)
}

#[test]
fn lower_ranked_work_takes_memory_higher_ranked_work_leaves_beside_its_booking() {
    // A PR's job needs 4 GiB where 1 GiB is left and nothing gives memory
    // back: it books the end of a running build, which leaves 1 GiB beside
    // it, so a small new job starts rather than leave the machine idle.
    let limits = Limits {
        timeline: Timeline {
            now: UnixTime::from_seconds(1_000),
            swap: 0,
            running: vec![crate::queue::timeline::Running {
                margin: 0,
                holds: 4 * GIB,
                end: crate::queue::timeline::End::In(10 * MINUTE),
            }],
        },
        ..one_gib_beside(Vec::new())
    };
    let queue = [
        ranked(job("pr-job", 4 * GIB), Priority::NORMAL, Tier::Checking),
        job("new-job", GIB / 2),
    ];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(pass.admitted, ["new-job"]);
    assert!(pass.displaced.is_empty());
}

#[test]
fn higher_ranked_work_takes_the_memory_of_lower_ranked_running_work() {
    let finishing = band(Priority::NORMAL, Tier::Finishing);
    let limits = one_gib_beside(vec![command_giver("build", finishing, 4 * GIB)]);
    let queue = [
        ranked(job("pr-job", 4 * GIB), Priority::NORMAL, Tier::Checking),
        ranked(command("test", 2 * GIB), Priority::NORMAL, Tier::Finishing),
    ];
    let pass = super::admit(&[], &queue, &limits, false);
    assert!(pass.admitted.is_empty(), "{:?}", pass.admitted);
    assert_eq!(displaced(&pass), [Giving::Run("build".into())]);
    // The job waits for the memory the command gives back, which the
    // lower-ranked command may not take meanwhile.
    let memory = HeldBy::Memory {
        needed: 4 * GIB,
        left: GIB,
        whole_machine: false,
    };
    assert_eq!(pass.held.get("pr-job"), Some(&memory));
    let behind = HeldBy::BehindBooking {
        booked: Some(UnixTime::EPOCH),
        ends: None,
    };
    assert_eq!(pass.held.get("test"), Some(&behind));
}

#[test]
fn lower_ranked_work_takes_what_a_claim_leaves_beside_it() {
    // The 5 GiB job claims the 4 GiB build's memory where 3 GiB is left,
    // which leaves 2 GiB beside it once the build gives its memory back.
    let finishing = band(Priority::NORMAL, Tier::Finishing);
    let limits = Limits {
        budget: Some(capacity::Budget {
            free: 3 * GIB,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only: 0,
        }),
        ..dynamic(free(3 * GIB))
    };
    let limits = Limits {
        givers: vec![command_giver("build", finishing, 4 * GIB)],
        ..limits
    };
    let pass_with = |test| {
        let queue = [
            ranked(job("pr-job", 5 * GIB), Priority::NORMAL, Tier::Checking),
            ranked(command("test", test), Priority::NORMAL, Tier::Finishing),
        ];
        super::admit(&[], &queue, &limits, false)
    };

    let fits = pass_with(GIB);
    assert_eq!(displaced(&fits), [Giving::Run("build".into())]);
    assert_eq!(fits.admitted, ["test"], "{:?}", fits.held);
    let too_big = pass_with(2 * GIB);
    assert!(too_big.admitted.is_empty(), "{:?}", too_big.admitted);
    assert!(matches!(
        too_big.held.get("test"),
        Some(HeldBy::BehindBooking { .. })
    ));
}

#[test]
fn work_beside_a_claim_counts_the_bytes_only_builds_may_claim() {
    // The 5 GiB job claims the 4 GiB build's memory from a budget 3 GiB
    // short, drawing 5 GiB of the 7 GiB only builds may claim. The 2 GiB
    // they keep leave room beside it, so the test waits only for memory.
    let finishing = band(Priority::NORMAL, Tier::Finishing);
    let limits = Limits {
        budget: Some(capacity::Budget {
            free: 0,
            deficit: 3 * GIB,
            unestimated: 2 * GIB,
            builds_only: 7 * GIB,
        }),
        givers: vec![command_giver("build", finishing, 4 * GIB)],
        ..dynamic(free(3 * GIB))
    };
    let queue = [
        ranked(job("pr-job", 5 * GIB), Priority::NORMAL, Tier::Checking),
        ranked(command("test", GIB), Priority::NORMAL, Tier::Finishing),
    ];

    let pass = super::admit(&[], &queue, &limits, false);

    assert_eq!(displaced(&pass), [Giving::Run("build".into())]);
    assert!(
        matches!(pass.held.get("test"), Some(HeldBy::Memory { .. })),
        "{:?}",
        pass.held
    );
}

#[test]
fn work_of_one_band_never_takes_memory_from_running_work() {
    let checking = band(Priority::NORMAL, Tier::Checking);
    let limits = one_gib_beside(vec![command_giver("build", checking, 4 * GIB)]);
    let queue = [ranked(
        job("pr-job", 4 * GIB),
        Priority::NORMAL,
        Tier::Checking,
    )];
    let pass = super::admit(&[], &queue, &limits, false);
    assert!(pass.displaced.is_empty());
}

#[test]
fn an_entry_a_count_holds_takes_no_memory_from_running_work() {
    let new = band(Priority::NORMAL, Tier::New);
    let limits = Limits {
        jobs: JobLimits {
            running: 1,
            fixed: Some(1),
            cpu: None,
        },
        ..one_gib_beside(vec![command_giver("build", new, 4 * GIB)])
    };
    let queue = [ranked(job("ci", 4 * GIB), Priority::URGENT, Tier::New)];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(pass.held.get("ci"), Some(&HeldBy::MaxJobs));
    assert!(pass.displaced.is_empty());
}

#[test]
fn idle_agents_give_memory_back_while_no_command_or_job_runs() {
    let idle = Giver::new(
        Giving::Agent("idle".into()),
        band(Priority::NORMAL, Tier::New),
        4 * GIB,
    );
    let limits = Limits {
        measured: capacity::Room::Idle { beside: None },
        ..one_gib_beside(vec![idle])
    };
    let queue = [ranked(
        command("build", 4 * GIB),
        Priority::NORMAL,
        Tier::Finishing,
    )];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(pass.admitted, ["build"]);
    assert_eq!(displaced(&pass), [Giving::Agent("idle".into())]);
}

#[test]
fn the_first_command_starts_whatever_its_estimate_and_takes_all_that_is_left() {
    let limits = Limits {
        measured: capacity::Room::Idle { beside: None },
        ..one_gib_beside(Vec::new())
    };
    let queue = [command("huge", 100 * GIB), command("tiny", 1)];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(pass.admitted, ["huge"]);
}

#[test]
fn a_paused_command_resumes_only_where_all_it_uses_fits_beside_outside_memory() {
    let paused = |(expected, whole), beside| {
        let limits = Limits {
            measured: capacity::Room::Idle {
                beside: Some(beside),
            },
            ..one_gib_beside(Vec::new())
        };
        let resume = Waiting {
            work: Work::Measured {
                expected: Some(expected),
                footprint: Some(certain(whole)),
                runs_for: None,
                after_stop: false,
            },
            ..job("resume", 0)
        };
        super::admit(&[], &[resume], &limits, false).admitted
    };
    // It holds 6 GiB of its 14 GiB in RAM, so its resume weighs 8 GiB.
    let holding = (8 * GIB, 14 * GIB);
    assert!(paused(holding, 10 * GIB).is_empty());
    assert_eq!(paused(holding, 14 * GIB), ["resume"]);
}

/// A first build that fits only while memory outside Shoal stays flat
/// waits, takes no memory from the idle agent it would displace, and books
/// no start, since no running build's end frees outside memory: a smaller
/// build behind it starts.
#[test]
fn the_first_build_waits_where_it_does_not_fit_beside_outside_memory() {
    let idle = Giver::new(
        Giving::Agent("idle".into()),
        band(Priority::NORMAL, Tier::New),
        4 * GIB,
    );
    let limits = Limits {
        measured: capacity::Room::Idle {
            beside: Some(8 * GIB),
        },
        ..one_gib_beside(vec![idle])
    };
    let rust = ranked(job("rust", 12 * GIB), Priority::NORMAL, Tier::Finishing);
    let pass = super::admit(&[], std::slice::from_ref(&rust), &limits, false);
    assert!(pass.admitted.is_empty());
    assert!(pass.displaced.is_empty(), "{:?}", pass.displaced);

    let lint = ranked(job("lint", 6 * GIB), Priority::NORMAL, Tier::Finishing);
    let pass = super::admit(&[], &[rust, lint], &limits, false);
    assert_eq!(pass.admitted, ["lint"]);
    let held = pass.held.get(&QueueEntryId::from("rust"));
    assert!(
        matches!(held, Some(HeldBy::Memory { needed, left, .. }) if *needed == 12 * GIB && *left == 8 * GIB),
        "{held:?}"
    );
}

/// A CI job expected to use `central` bytes plus a `margin` for how far
/// its predictions miss.
fn noisy_job(id: &str, central: u64, margin: u64) -> Waiting {
    let estimate = shoal_protocol::runs::Estimate {
        memory: central + margin,
        source: shoal_protocol::runs::EstimateSource::Own,
        margin: Some(shoal_protocol::runs::Margin {
            memory: margin,
            errors: shoal_protocol::runs::EstimateSource::Own,
        }),
        duration: None,
    };
    let cost = capacity::JobCost {
        estimate: Some(estimate),
        ..capacity::JobCost::default()
    };
    Waiting {
        work: Work::Job { cost },
        ..job(id, 0)
    }
}

/// Desktop on 16 December: about 21 GiB left beside memory outside Shoal,
/// and every waiting build's margin pushing its estimate past that. With
/// no build running, none would ever finish to correct its estimate.
#[test]
fn an_idle_machine_starts_the_first_build_whose_central_prediction_fits_beside_outside_memory() {
    let limits = Limits {
        measured: capacity::Room::Idle {
            beside: Some(21 * GIB),
        },
        ..one_gib_beside(Vec::new())
    };
    let rust = noisy_job("rust", 12 * GIB, 15 * GIB);
    let command = Waiting {
        work: Work::Measured {
            expected: Some(22 * GIB),
            footprint: Some(capacity::Footprint {
                whole: 22 * GIB,
                central: 7 * GIB,
            }),
            runs_for: None,
            after_stop: false,
        },
        ..job("command", 0)
    };
    let pass = super::admit(&[], &[rust, command], &limits, false);
    assert_eq!(pass.admitted, ["rust"]);
    let given_way = pass.margin_given_way.get(&QueueEntryId::from("rust"));
    assert_eq!(given_way, Some(&(21 * GIB)));
}

#[test]
fn a_build_waits_where_even_its_central_prediction_passes_what_outside_memory_leaves() {
    let limits = Limits {
        measured: capacity::Room::Idle {
            beside: Some(21 * GIB),
        },
        ..one_gib_beside(Vec::new())
    };
    let seed = noisy_job("seed", 22 * GIB, 6 * GIB);
    let pass = super::admit(&[], std::slice::from_ref(&seed), &limits, false);
    assert!(pass.admitted.is_empty());
    let held = pass.held.get(&QueueEntryId::from("seed"));
    assert!(
        matches!(held, Some(HeldBy::Memory { needed, left, .. }) if *needed == 22 * GIB && *left == 21 * GIB),
        "{held:?}"
    );
}

#[test]
fn a_build_whose_whole_estimate_fits_beside_outside_memory_keeps_its_margin() {
    let limits = Limits {
        measured: capacity::Room::Idle {
            beside: Some(21 * GIB),
        },
        ..one_gib_beside(Vec::new())
    };
    let lint = noisy_job("lint", 4 * GIB, 2 * GIB);
    let pass = super::admit(&[], std::slice::from_ref(&lint), &limits, false);
    assert_eq!(pass.admitted, ["lint"]);
    assert!(
        pass.margin_given_way.is_empty(),
        "{:?}",
        pass.margin_given_way
    );
}

/// Beside running builds whose margins pool to 3 GiB, a job of a 6 GiB
/// median and a 4 GiB margin grows the pool by 2 GiB, so it needs 8 GiB
/// rather than 10 GiB.
#[test]
fn a_build_beside_running_builds_reserves_what_its_margin_adds_to_their_pool() {
    let pooled = |pool| {
        let limits = Limits {
            margin_pool: pool,
            ..dynamic(free(9 * GIB))
        };
        let job = noisy_job("rust", 6 * GIB, 4 * GIB);
        super::admit(&[], &[job], &limits, false).admitted
    };
    assert_eq!(pooled(3 * GIB), ["rust"]);
    assert!(pooled(0).is_empty(), "alone, it keeps its whole margin");
}

/// A stopped command the pass leaves out until healthy readings recover
/// does not join the pool, so the build after it still counts its whole
/// margin.
#[test]
fn a_build_the_pass_leaves_out_does_not_join_the_pool() {
    let measured = |id, after_stop| Waiting {
        work: Work::Measured {
            expected: Some(10 * GIB),
            footprint: Some(capacity::Footprint {
                whole: 10 * GIB,
                central: 6 * GIB,
            }),
            runs_for: None,
            after_stop,
        },
        ..job(id, 0)
    };
    let limits = dynamic(free(9 * GIB));
    let queue = [measured("stopped", true), measured("next", false)];
    let pass = super::admit(&[], &queue, &limits, false);
    assert!(pass.admitted.is_empty(), "{:?}", pass.admitted);
}

/// Each build the pass starts joins the pool, so the next adds less.
#[test]
fn builds_a_pass_starts_join_the_pool() {
    let limits = Limits {
        margin_pool: 3 * GIB,
        ..dynamic(free(17 * GIB))
    };
    let noisy = |id| Waiting {
        work: Work::Measured {
            expected: Some(10 * GIB),
            footprint: Some(capacity::Footprint {
                whole: 10 * GIB,
                central: 6 * GIB,
            }),
            runs_for: None,
            after_stop: false,
        },
        ..job(id, 0)
    };
    let queue = [noisy("first"), noisy("second")];
    let pass = super::admit(&[], &queue, &limits, false);
    // 8 GiB, then 6 GiB and the 1.4 GiB the second margin adds to 5 GiB.
    assert_eq!(pass.admitted, ["first", "second"]);
}

#[test]
fn a_job_beside_agents_and_no_build_starts_whatever_its_estimate() {
    // Agents run, but no job, command or seed build.
    let limits = Limits {
        measured: capacity::Room::Idle { beside: None },
        ..one_gib_beside(Vec::new())
    };
    let queue = [
        ranked(job("huge-job", 10 * GIB), Priority::NORMAL, Tier::Checking),
        command("small", GIB / 2),
    ];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(pass.admitted, ["huge-job"]);
}

#[test]
fn an_entry_needing_all_that_is_left_takes_none_of_it() {
    // As admission, the target needs more left than an entry's estimate.
    let limits = one_gib_beside(Vec::new());
    let queue = [command("exact", GIB)];
    let pass = super::admit(&[], &queue, &limits, false);
    let booked = HeldBy::Booked {
        needed: GIB,
        left: GIB,
        whole_machine: false,
        at: None,
    };
    assert_eq!(pass.held.get("exact"), Some(&booked));
}

#[test]
fn the_first_command_takes_the_exception_even_where_it_fits() {
    let idle = Giver::new(
        Giving::Agent("idle".into()),
        band(Priority::NORMAL, Tier::New),
        4 * GIB,
    );
    let limits = Limits {
        measured: capacity::Room::Idle { beside: None },
        budget: Some(capacity::Budget {
            free: 4 * GIB,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only: 0,
        }),
        givers: vec![idle],
        ..one_gib_left()
    };
    let finishing = |entry| ranked(entry, Priority::NORMAL, Tier::Finishing);
    let queue = [
        finishing(command("small", GIB)),
        finishing(command("huge", 100 * GIB)),
    ];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(pass.admitted, ["small"]);
    assert!(pass.displaced.is_empty(), "{:?}", pass.displaced);
}

#[test]
fn a_job_its_count_holds_leaves_the_exception_to_the_first_command() {
    let limits = Limits {
        measured: capacity::Room::Idle { beside: None },
        jobs: JobLimits {
            running: 1,
            fixed: Some(1),
            cpu: None,
        },
        ..one_gib_beside(Vec::new())
    };
    let queue = [
        ranked(job("huge-job", 10 * GIB), Priority::NORMAL, Tier::Checking),
        command("build", 2 * GIB),
    ];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(pass.admitted, ["build"]);
}

#[test]
fn a_count_with_room_left_holds_a_build_memory_does_not_fit() {
    let counts = Limits {
        global: Some(4),
        jobs: JobLimits {
            fixed: Some(4),
            ..JobLimits::default()
        },
        ..one_gib_beside(Vec::new())
    };
    let queue = [
        job("ci", 2 * GIB),
        waiting(&[("agent", "a")]).remove(0),
        command("build", 2 * GIB),
    ];
    // The job books and the build behind it waits for it. The agent starts.
    let booked = HeldBy::Booked {
        needed: 2 * GIB,
        left: GIB,
        whole_machine: false,
        at: None,
    };
    let behind = HeldBy::BehindBooking {
        booked: None,
        ends: None,
    };
    assert_eq!(
        held(&[], &queue, &counts),
        [("build".to_owned(), behind), ("ci".to_owned(), booked)]
    );
}

#[test]
fn the_first_command_starts_where_reservations_leave_no_budget() {
    let limits = Limits {
        measured: capacity::Room::Idle { beside: None },
        budget: Some(capacity::Budget {
            free: 0,
            deficit: 2 * GIB,
            unestimated: 2 * GIB,
            builds_only: 0,
        }),
        ..one_gib_left()
    };
    let pass = super::admit(&[], &[command("build", GIB)], &limits, false);
    assert_eq!(pass.admitted, ["build"]);
}

#[test]
fn a_job_takes_an_idle_agents_memory_under_an_agent_count() {
    let idle = Giver::new(
        Giving::Agent("idle".into()),
        band(Priority::NORMAL, Tier::New),
        4 * GIB,
    );
    let limits = Limits {
        global: Some(4),
        ..one_gib_beside(vec![idle])
    };
    let queue = [
        ranked(job("pr-job", 4 * GIB), Priority::NORMAL, Tier::Checking),
        ranked(command("test", 4 * GIB), Priority::NORMAL, Tier::Checking),
    ];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(displaced(&pass), [Giving::Agent("idle".into())]);
    // The command behind the job waits for it to start in the agent's
    // memory.
    let behind = HeldBy::BehindBooking {
        booked: Some(UnixTime::EPOCH),
        ends: None,
    };
    assert_eq!(pass.held.get("test"), Some(&behind));
}

#[test]
fn a_claim_leaves_the_room_its_admission_needs() {
    let idle = Giver::new(
        Giving::Agent("idle".into()),
        band(Priority::NORMAL, Tier::New),
        8 * GIB,
    );
    let limits = Limits {
        budget: Some(capacity::Budget {
            free: 4 * GIB,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only: 0,
        }),
        givers: vec![idle],
        measured: free(4 * GIB),
        ..one_gib_left()
    };
    let queue = [ranked(
        job("pr-job", 4 * GIB),
        Priority::NORMAL,
        Tier::Checking,
    )];
    let pass = super::admit(&[], &queue, &limits, false);
    // The job needs more than 4 GiB free, which only the agent's sleep
    // leaves.
    assert_eq!(displaced(&pass), [Giving::Agent("idle".into())]);
}

/// Less than 1 GiB is left, and a build that ranks above waits for memory
/// that lower-ranked work and an idle agent hold.
#[test]
fn an_agent_starts_and_restores_with_no_memory_left_and_a_build_waiting() {
    let low = band(Priority::LOW, Tier::New);
    let new = band(Priority::NORMAL, Tier::New);
    let givers = || {
        vec![
            command_giver("running", low, 4 * GIB),
            Giver::new(Giving::Agent("idle".into()), low, 4 * GIB),
        ]
    };
    let short = |givers| Limits {
        budget: Some(capacity::Budget {
            free: GIB / 2,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only: 0,
        }),
        givers,
        ..dynamic(free(GIB / 2))
    };
    let agents = [
        launch("launched"),
        restore("resumed"),
        Waiting {
            work: Work::OneShot { after_stop: false },
            ..job("oneshot", 0)
        },
    ];
    for agent in agents {
        let id = agent.id.clone();
        // Alone, it takes memory from no running work and no idle agent.
        let alone = [ranked(agent.clone(), Priority::URGENT, Tier::New)];
        let pass = super::admit(&[], &alone, &short(givers()), false);
        assert_eq!(pass.admitted, std::slice::from_ref(&id));
        assert!(pass.displaced.is_empty(), "{id}: {:?}", pass.displaced);
        // Behind a build that waits for memory, it starts all the same.
        let running = command_giver("running", new, 4 * GIB);
        let behind = [command("big", 10 * GIB), agent];
        let pass = super::admit(&[], &behind, &short(vec![running]), false);
        assert_eq!(pass.admitted, [id]);
        assert!(
            matches!(pass.held.get("big"), Some(HeldBy::Booked { .. })),
            "{:?}",
            pass.held
        );
    }
}

/// An agent's start takes nothing from what builds may claim, so a build
/// that fits starts in the same pass.
#[test]
fn an_agent_s_start_leaves_builds_their_memory() {
    let queue = [launch("agent"), command("build", GIB)];
    let pass = super::admit(&[], &queue, &dynamic(free(3 * GIB / 2)), false);
    assert_eq!(pass.admitted, ["agent", "build"]);
}

#[test]
fn a_seed_build_nothing_needs_takes_memory_from_no_running_work() {
    let low = band(Priority::LOW, Tier::Conflicting);
    let givers = vec![
        command_giver("build", low, 4 * GIB),
        Giver::new(Giving::Agent("idle".into()), low, 4 * GIB),
    ];
    let seed = Waiting {
        band: Band::Unranked,
        ..command("seed", 4 * GIB)
    };
    let pass = super::admit(&[], &[seed], &one_gib_beside(givers), false);
    assert!(pass.admitted.is_empty(), "{:?}", pass.admitted);
    assert_eq!(displaced(&pass), []);
}

#[test]
fn a_full_slot_limit_names_its_hold_where_the_readings_hold_the_entry_too() {
    // Low disk, and repository a's one slot taken.
    let limits = Limits {
        room: capacity::AgentRoom::Held(HeldBy::Disk),
        ..limits(Some(2), &[("a", Some(1))])
    };
    let queue = waiting(&[("a1", "a")]);
    assert_eq!(
        held(&["a"], &queue, &limits),
        [("a1".into(), HeldBy::RepositoryLimit)]
    );
}

#[test]
fn a_chat_without_a_repository_meets_the_machines_limits_alone() {
    let chat = |light| Waiting {
        id: "chat".into(),
        repository: None,
        work: Work::Launch { at_once: false },
        light,
        band: band(Priority::default(), Tier::New),
    };
    // Repository a's one slot is taken, and the machine has another.
    let limits = limits(Some(2), &[("a", Some(1))]);
    let in_a = Some(RepositoryId::from("a"));
    let pass =
        |occupied: &[Option<RepositoryId>], entry| super::admit(occupied, &[entry], &limits, false);
    assert_eq!(
        pass(std::slice::from_ref(&in_a), chat(false)).admitted,
        ["chat"]
    );
    // Its slot fills the machine for a heavy chat, but not for a light one.
    let full = [in_a, None];
    let held = pass(&full, chat(false)).held;
    assert_eq!(
        held.get(&QueueEntryId::from("chat")),
        Some(&HeldBy::MaxHeavyAgents)
    );
    assert_eq!(pass(&full, chat(true)).admitted, ["chat"]);
    // It counts toward no repository's limit.
    let in_repository = waiting(&[("a1", "a")]).remove(0);
    assert_eq!(pass(&[None], in_repository).admitted, ["a1"]);
}

#[test]
fn commands_start_while_their_memory_fits_and_take_it_from_those_after_them() {
    let limits = dynamic(free(10 * GIB));
    let waiting = [command("build", 6 * GIB), command("test", 6 * GIB)];
    assert_eq!(admit(&[], &waiting, &limits, false), ["build"]);
    assert_eq!(
        held(&[], &waiting, &limits),
        [(
            "test".into(),
            HeldBy::Booked {
                needed: 6 * GIB,
                left: 4 * GIB,
                whole_machine: false,
                at: None,
            }
        )]
    );
    // An agent after one waits for the next pass, which measures it.
    let launch = Waiting {
        work: Work::Launch { at_once: false },
        ..job("launch", 0)
    };
    let started = admit(&[], &[command("small", GIB), launch], &limits, false);
    assert_eq!(started, ["small"]);
}

#[test]
fn an_idle_machine_starts_one_command_whatever_it_needs() {
    let limits = Limits {
        measured: capacity::Room::Idle { beside: None },
        ..limits(None, &[])
    };
    let waiting = [command("huge", 100 * GIB), command("tiny", 1)];
    assert_eq!(admit(&[], &waiting, &limits, false), ["huge"]);
}

#[test]
fn a_command_waits_for_low_disk_under_a_count() {
    let waiting = [command("build", GIB)];
    let fixed = limits(Some(4), &[]);
    assert_eq!(admit(&[], &waiting, &fixed, false), ["build"]);
    let low_disk = Limits {
        measured: capacity::Room::Held(HeldBy::Disk),
        ..limits(Some(4), &[])
    };
    assert_eq!(
        held(&[], &waiting, &low_disk),
        [("build".into(), HeldBy::Disk)]
    );
}

#[test]
fn a_stopped_command_waits_for_healthy_readings() {
    let stopped = Waiting {
        work: Work::Measured {
            expected: Some(GIB),
            footprint: Some(certain(GIB)),
            runs_for: None,
            after_stop: true,
        },
        ..job("stopped", 0)
    };
    let limits = Limits {
        measured: free(10 * GIB),
        ..limits(None, &[])
    };
    assert!(admit(&[], std::slice::from_ref(&stopped), &limits, false).is_empty());
    assert_eq!(admit(&[], &[stopped], &limits, true), ["stopped"]);
}

#[test]
fn a_command_waits_for_the_pass_that_measures_a_job_started_before_it() {
    let limits = limits(None, &[]);
    let waiting = [job("ci", 8 * GIB), command("test", 8 * GIB)];
    assert_eq!(admit(&[], &waiting, &limits, false), ["ci"]);
}

#[tokio::test]
async fn disk_admission_reads_the_directory_of_a_repository_without_workspaces() {
    let fixture = crate::stand_in::Fixture::new().await;
    // Its seed builds there, on a disk no workspace may share.
    let repo = fixture.repository().await;
    let paths = fixture
        .agents
        .admission_paths(&*fixture.daemon)
        .await
        .unwrap();
    assert!(paths.contains(&repo.workspaces_dir), "{paths:?}");
}

/// A pooled start the hub offers, in repository `a`.
fn pooled(id: &str) -> Waiting {
    Waiting {
        work: Work::Pooled,
        ..waiting(&[(id, "a")]).remove(0)
    }
}

#[test]
fn a_pooled_start_bids_whatever_memory_is_left_and_waits_for_readings_and_limits() {
    let new = band(Priority::NORMAL, Tier::New);
    let queue = [ranked(pooled("pooled"), Priority::URGENT, Tier::New)];
    let limits = |room| Limits {
        room,
        budget: Some(capacity::Budget {
            free: 0,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only: 0,
        }),
        ..one_gib_beside(vec![command_giver("build", new, 4 * GIB)])
    };
    let pass = super::admit(&[], &queue, &limits(capacity::AgentRoom::Open), false);
    assert_eq!(pass.admitted, ["pooled"]);
    assert!(pass.displaced.is_empty(), "{:?}", pass.displaced);
    assert!(pass.displacing.is_empty(), "{:?}", pass.displacing);
    assert!(pass.claimants.is_empty(), "{:?}", pass.claimants);

    let held = limits(capacity::AgentRoom::Held(unread()));
    let pass = super::admit(&[], &queue, &held, false);
    assert_eq!(pass.held.get("pooled"), Some(&unread()));
    let staggered = limits(capacity::AgentRoom::Staggered);
    assert!(admit(&[], &queue, &staggered, false).is_empty());

    let full = self::limits(Some(1), &[("a", None)]);
    assert!(admit(&["a".into()], &queue, &full, false).is_empty());
    let repository_full = self::limits(Some(3), &[("a", Some(1))]);
    assert!(admit(&["a".into()], &queue, &repository_full, false).is_empty());
}

/// A pooled start the hub granted this machine, of `band`.
fn won_start(id: &str, band: Band) -> Won {
    Won {
        id: id.into(),
        band,
        job: None,
    }
}

/// A pooled CI job the hub granted this machine, of `band`, expected to
/// use `memory`.
fn won_job(id: &str, band: Band, memory: u64) -> Won {
    Won {
        job: Some(capacity::JobCost::counted_at(memory)),
        ..won_start(id, band)
    }
}

/// A pooled CI job the hub offers, in repository `a`, expected to use
/// `memory`.
fn pooled_job(id: &str, memory: u64) -> Waiting {
    let cost = capacity::JobCost::counted_at(memory);
    Waiting {
        work: Work::PooledJob { cost },
        ..job(id, memory)
    }
}

#[test]
fn a_job_s_bid_keeps_its_room_from_local_work_after_it() {
    // The local job would fit beside the build, which it may not displace.
    let new = band(Priority::NORMAL, Tier::New);
    let limits = one_gib_beside(vec![command_giver("build", new, 4 * GIB)]);
    let queue = [
        ranked(pooled_job("pooled", 2 * GIB), Priority::URGENT, Tier::New),
        ranked(job("small", GIB / 4), Priority::NORMAL, Tier::New),
    ];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(pass.admitted, ["pooled"]);
    let booked = HeldBy::Booked {
        needed: GIB / 4,
        left: 0,
        whole_machine: false,
        at: None,
    };
    assert_eq!(pass.held.get("small"), Some(&booked));
}

#[test]
fn a_won_start_displaces_nothing_and_keeps_no_memory_from_waiting_builds() {
    let new = band(Priority::NORMAL, Tier::New);
    let urgent = band(Priority::URGENT, Tier::New);
    let limits = Limits {
        won: vec![won_start("pooled-won", urgent)],
        ..one_gib_beside(vec![command_giver("build", new, 4 * GIB)])
    };
    let queue = [ranked(job("small", GIB / 2), Priority::NORMAL, Tier::New)];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(pass.won, ["pooled-won"]);
    assert_eq!(pass.admitted, ["small"]);
    assert!(pass.displaced.is_empty(), "{:?}", pass.displaced);
    assert_eq!(pass.claimants, [("small".into(), new)]);
}

#[test]
fn a_won_job_draws_on_the_bytes_only_builds_may_claim() {
    let new = band(Priority::NORMAL, Tier::New);
    let urgent = band(Priority::URGENT, Tier::New);
    let beside = |won, builds_only| Limits {
        won: vec![won],
        budget: Some(capacity::Budget {
            free: GIB,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only,
        }),
        ..one_gib_beside(vec![command_giver("build", new, 4 * GIB)])
    };
    let running = [Giving::Run("build".into())];

    let job = |pool| {
        super::admit(
            &[],
            &[],
            &beside(won_job("job", urgent, 3 * GIB), pool),
            false,
        )
    };
    assert_eq!(displaced(&job(0)), running);
    assert!(displaced(&job(3 * GIB)).is_empty(), "{:?}", job(3 * GIB));
}

#[test]
fn a_won_starts_launch_takes_the_slot_its_claim_holds() {
    let urgent = band(Priority::URGENT, Tier::New);
    let limits = Limits {
        global: Some(1),
        won: vec![won_start("won", urgent)],
        ..one_gib_beside(Vec::new())
    };
    let launch = ranked(
        waiting(&[("won", "a")]).remove(0),
        Priority::URGENT,
        Tier::New,
    );
    let claim = [Some("a".into())];
    let pass = super::admit(&claim, &[launch], &limits, false);
    assert_eq!(pass.admitted, ["won"]);
}

#[test]
fn a_reserved_launch_goes_first_and_waits_for_the_readings() {
    let mut queue = waiting(&[("other", "a"), ("won", "a")]);
    queue[1].work = Work::Launch { at_once: true };
    let mut limits = dynamic(free(10 * GIB));
    limits.won.push(won_start("won", queue[1].band));
    let occupied = [RepositoryId::from("a")];
    assert_eq!(admit(&occupied, &queue, &limits, false), ["won"]);
    for room in [
        capacity::AgentRoom::Staggered,
        capacity::AgentRoom::Held(HeldBy::Pressure),
    ] {
        limits.room = room;
        let started = admit(&occupied, &queue, &limits, false);
        assert!(started.is_empty(), "{started:?}");
    }
}

#[test]
fn a_build_without_an_estimate_starts_as_the_first_whatever_it_needs() {
    let limits = Limits {
        measured: capacity::Room::Idle { beside: None },
        ..limits(None, &[])
    };
    assert_eq!(admit(&[], &[unestimated("new")], &limits, false), ["new"]);
    let unknown_job = Waiting {
        work: Work::Job {
            cost: capacity::JobCost::default(),
        },
        ..job("ci", 0)
    };
    assert_eq!(admit(&[], &[unknown_job], &limits, false), ["ci"]);
}

#[test]
fn a_build_without_an_estimate_counts_at_its_assumed_memory_beside_others() {
    let roomy = Limits {
        measured: free(30 * GIB),
        ..limits(None, &[])
    };
    assert_eq!(admit(&[], &[unestimated("new")], &roomy, false), ["new"]);
    let tight = Limits {
        measured: free(GIB),
        ..limits(None, &[])
    };
    let needs = HeldBy::Memory {
        needed: 2 * GIB,
        left: GIB,
        whole_machine: false,
    };
    assert_eq!(
        held(&[], &[unestimated("new")], &tight),
        [("new".into(), needs)]
    );
}

#[test]
fn a_build_without_an_estimate_never_passes_one_that_waits_ahead() {
    let limits = Limits {
        measured: free(GIB),
        ..limits(None, &[])
    };
    let waiting = [command("big", 8 * GIB), unestimated("new")];
    let held = held(&[], &waiting, &limits);
    assert_eq!(held[1], ("new".into(), HeldBy::Unestimated));
}

#[test]
fn builds_ranked_below_one_without_an_estimate_wait_until_it_starts() {
    let limits = Limits {
        measured: free(GIB),
        ..limits(None, &[])
    };
    let waiting = [
        unestimated("new"),
        command("small", GIB / 2),
        job("ci", GIB / 2),
    ];
    let needs = HeldBy::Memory {
        needed: 2 * GIB,
        left: GIB,
        whole_machine: false,
    };
    assert_eq!(
        held(&[], &waiting, &limits),
        [
            ("ci".into(), HeldBy::BehindUnestimated),
            ("new".into(), needs),
            ("small".into(), HeldBy::BehindUnestimated),
        ]
    );
}

#[test]
fn a_job_a_limit_of_its_kind_holds_holds_back_no_build_without_an_estimate() {
    let limits = Limits {
        jobs: JobLimits {
            fixed: Some(1),
            running: 1,
            ..JobLimits::default()
        },
        ..limits(None, &[])
    };
    let unknown_job = Waiting {
        work: Work::Job {
            cost: capacity::JobCost::default(),
        },
        ..job("ci", 0)
    };
    let waiting = [unknown_job, unestimated("new"), command("small", GIB)];
    assert_eq!(
        held(&[], &waiting, &limits),
        [("ci".into(), HeldBy::MaxJobs)]
    );
}

/// Limits whose readings leave 6 GiB for jobs and whose target set has
/// 2 GiB free beside `givers`, with `running` jobs under a
/// `machine.max_jobs` of `max_jobs`.
fn jobs_beside(givers: Vec<Giver>, (running, max_jobs): (u32, Option<u32>)) -> Limits {
    Limits {
        jobs: JobLimits {
            running,
            fixed: max_jobs,
            ..JobLimits::default()
        },
        givers,
        budget: Some(capacity::Budget {
            free: 2 * GIB,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only: 0,
        }),
        ..dynamic(free(6 * GIB))
    }
}

#[test]
fn a_pooled_job_bid_displaces_nothing_and_says_so() {
    let new = band(Priority::NORMAL, Tier::New);
    let limits = jobs_beside(vec![command_giver("build", new, 4 * GIB)], (0, None));
    let queue = [ranked(
        pooled_job("pooled", 4 * GIB),
        Priority::URGENT,
        Tier::New,
    )];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(pass.admitted, ["pooled"]);
    assert!(pass.displaced.is_empty(), "{:?}", pass.displaced);
    assert!(pass.claimants.is_empty(), "{:?}", pass.claimants);
    assert_eq!(pass.displacing, ["pooled".into()].into());
}

#[test]
fn a_pooled_job_bid_waits_for_the_job_limits() {
    let queue = [pooled_job("pooled", GIB)];
    let full = jobs_beside(Vec::new(), (1, Some(1)));
    let pass = super::admit(&[], &queue, &full, false);
    assert_eq!(pass.held.get("pooled"), Some(&HeldBy::MaxJobs));
    let room = jobs_beside(Vec::new(), (0, Some(1)));
    assert_eq!(admit(&[], &queue, &room, false), ["pooled"]);
}

#[test]
fn a_won_job_starts_past_the_job_limits_its_claim_counted() {
    // Its claim counts as the one running job, so the other job waits.
    let new = band(Priority::NORMAL, Tier::New);
    let limits = Limits {
        won: vec![won_job("won", new, GIB)],
        ..jobs_beside(Vec::new(), (1, Some(1)))
    };
    let queue = [
        ranked(job("urgent", GIB), Priority::URGENT, Tier::New),
        job("won", GIB),
    ];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(pass.admitted, ["won"]);
    assert_eq!(pass.held.get("urgent"), Some(&HeldBy::MaxJobs));
}

/// A running 4 GiB build ends in five minutes. The urgent command that needs
/// its room books that end, though the hub granted a lower-ranked job that
/// no longer fits.
#[test]
fn a_won_job_that_no_longer_fits_leaves_the_booking_to_work_ranked_above_it() {
    let new = band(Priority::NORMAL, Tier::New);
    let ends = Duration::from_secs(300);
    let now = UnixTime::from_seconds(1_000);
    let limits = Limits {
        won: vec![won_job("won", new, 5 * GIB)],
        timeline: Timeline {
            now,
            running: vec![Running {
                holds: 4 * GIB,
                margin: 0,
                end: End::In(ends),
            }],
            swap: 0,
        },
        ..jobs_beside(Vec::new(), (1, None))
    };
    let queue = [
        ranked(command("urgent", 5 * GIB), Priority::URGENT, Tier::New),
        job("won", 5 * GIB),
    ];

    let pass = super::admit(&[], &queue, &limits, false);

    assert!(pass.admitted.is_empty(), "{:?}", pass.admitted);
    let booked = pass.held.get("urgent");
    assert!(
        matches!(booked, Some(HeldBy::Booked { at: Some(at), .. }) if *at == now + ends),
        "{booked:?}"
    );
    let behind = pass.held.get("won");
    assert!(
        matches!(behind, Some(HeldBy::BehindBooking { .. })),
        "{behind:?}"
    );
}

/// The won job's claim takes one of two slots, so a job that fits beside its
/// booking takes the other.
#[test]
fn a_booked_won_job_leaves_the_free_job_slot_to_others() {
    let new = band(Priority::NORMAL, Tier::New);
    let limits = Limits {
        won: vec![won_job("won", new, 5 * GIB)],
        timeline: Timeline {
            now: UnixTime::from_seconds(1_000),
            running: vec![Running {
                holds: 6 * GIB,
                margin: 0,
                end: End::In(Duration::from_secs(300)),
            }],
            swap: 0,
        },
        ..jobs_beside(Vec::new(), (1, Some(2)))
    };

    let pass = super::admit(
        &[],
        &[job("won", 5 * GIB), job("beside", GIB)],
        &limits,
        false,
    );

    assert!(
        matches!(pass.held.get("won"), Some(HeldBy::Booked { .. })),
        "{:?}",
        pass.held
    );
    assert_eq!(pass.admitted, ["beside"], "{:?}", pass.held);
}

/// The command and the won job each fit the 2 GiB left, but not both.
#[test]
fn a_won_job_starts_after_work_ranked_above_it() {
    let new = band(Priority::NORMAL, Tier::New);
    let limits = Limits {
        won: vec![won_job("won", new, GIB + GIB / 2)],
        ..jobs_beside(Vec::new(), (1, None))
    };
    let queue = [
        ranked(
            command("urgent", GIB + GIB / 2),
            Priority::URGENT,
            Tier::New,
        ),
        job("won", GIB + GIB / 2),
    ];

    let pass = super::admit(&[], &queue, &limits, false);

    assert_eq!(pass.admitted, ["urgent"], "{:?}", pass.held);
}

#[test]
fn a_won_job_displaces_lower_ranked_running_work_and_starts() {
    let new = band(Priority::NORMAL, Tier::New);
    let urgent = band(Priority::URGENT, Tier::New);
    let limits = Limits {
        won: vec![won_job("won", urgent, 4 * GIB)],
        ..jobs_beside(vec![command_giver("build", new, 4 * GIB)], (1, None))
    };
    let queue = [ranked(job("won", 4 * GIB), Priority::URGENT, Tier::New)];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(displaced(&pass), [Giving::Run("build".into())]);
    assert_eq!(pass.admitted, ["won"]);
}

#[test]
fn a_won_job_waits_where_outside_memory_grew_past_it_since_its_bid() {
    let urgent = band(Priority::URGENT, Tier::New);
    // A lower-ranked idle agent holds 4 GiB beside 4 GiB free, but even
    // all of it cannot make room for the job beside outside memory.
    let idle = Giver::new(
        Giving::Agent("idle".into()),
        band(Priority::NORMAL, Tier::New),
        4 * GIB,
    );
    let limits = Limits {
        measured: capacity::Room::Idle {
            beside: Some(8 * GIB),
        },
        won: vec![won_job("won", urgent, 12 * GIB)],
        ..jobs_beside(vec![idle], (1, None))
    };
    let queue = [ranked(job("won", 12 * GIB), Priority::URGENT, Tier::New)];
    let pass = super::admit(&[], &queue, &limits, false);
    assert!(pass.admitted.is_empty(), "{:?}", pass.admitted);
    assert!(pass.displaced.is_empty(), "{:?}", pass.displaced);
    assert!(pass.held.contains_key("won"), "{:?}", pass.held);
}

#[test]
fn a_won_job_whose_entry_is_not_queued_yet_keeps_its_room_at_its_rank() {
    let normal = band(Priority::NORMAL, Tier::New);
    let pass = |memory, other| {
        let limits = Limits {
            won: vec![won_job("pooled-won", normal, memory)],
            ..jobs_beside(Vec::new(), (1, None))
        };
        super::admit(&[], &[other], &limits, false)
    };
    let low = || ranked(job("low", GIB), Priority::LOW, Tier::New);
    let urgent = ranked(job("urgent", GIB), Priority::URGENT, Tier::New);
    let half_left = GIB + GIB / 2;

    let kept = pass(half_left, low());
    assert!(kept.admitted.is_empty(), "{:?}", kept.admitted);
    assert_eq!(kept.claimants, [("pooled-won".into(), normal)]);
    assert_eq!(pass(half_left, urgent).admitted, ["urgent"]);
    // One that no longer fits takes no room.
    assert_eq!(pass(6 * GIB, low()).admitted, ["low"]);
}

#[test]
fn a_seed_build_fits_only_where_no_won_job_claims_its_room() {
    // The 1.5 GiB job and the 1 GiB seed build each fit the 2 GiB builds
    // may take, but not both.
    let urgent = band(Priority::URGENT, Tier::New);
    let queue = [ranked(command("seed", GIB), Priority::NORMAL, Tier::New)];
    let limits = |won| Limits {
        won,
        ..jobs_beside(Vec::new(), (1, None))
    };
    let claimed = limits(vec![won_job("pooled-won", urgent, GIB + GIB / 2)]);
    assert!(admit(&[], &queue, &claimed, false).is_empty());
    // A job held for its seed build claims nothing, so the build starts.
    assert_eq!(admit(&[], &queue, &limits(Vec::new()), false), ["seed"]);
}

#[test]
fn a_won_job_its_machine_has_no_room_for_waits_there() {
    let new = band(Priority::NORMAL, Tier::New);
    let limits = Limits {
        won: vec![won_job("won", new, 8 * GIB)],
        ..jobs_beside(vec![command_giver("build", new, 4 * GIB)], (1, None))
    };
    let pass = super::admit(&[], &[job("won", 8 * GIB)], &limits, false);
    assert!(pass.admitted.is_empty(), "{:?}", pass.admitted);
    assert!(
        matches!(pass.held.get("won"), Some(HeldBy::Booked { .. })),
        "{:?}",
        pass.held
    );
}

#[test]
fn a_pooled_job_bids_for_memory_only_its_win_frees() {
    let new = band(Priority::NORMAL, Tier::New);
    let limits = Limits {
        measured: free(2 * GIB),
        ..jobs_beside(vec![command_giver("build", new, 4 * GIB)], (0, None))
    };
    let urgent = |entry| ranked(entry, Priority::URGENT, Tier::New);
    let pass = super::admit(
        &[],
        &[urgent(pooled_job("pooled", 4 * GIB))],
        &limits,
        false,
    );
    assert_eq!(pass.admitted, ["pooled"]);
    assert_eq!(pass.displacing, ["pooled".into()].into());
    assert!(pass.displaced.is_empty(), "{:?}", pass.displaced);
    // A local job waits for the memory its claim makes running work give
    // back.
    let pass = super::admit(&[], &[urgent(job("local", 4 * GIB))], &limits, false);
    assert!(pass.admitted.is_empty(), "{:?}", pass.admitted);
    assert!(!pass.displaced.is_empty(), "the claim displaces the build");
    // A critical reading holds the bid back all the same.
    let held = Limits {
        measured: capacity::Room::Held(unread()),
        ..limits
    };
    let pass = super::admit(&[], &[urgent(pooled_job("pooled", 4 * GIB))], &held, false);
    assert_eq!(pass.held.get("pooled"), Some(&unread()));
}

#[test]
fn a_pooled_job_bid_on_an_idle_machine_says_it_displaces_idle_agents() {
    let low = band(Priority::LOW, Tier::New);
    let limits = Limits {
        measured: capacity::Room::Idle { beside: None },
        givers: vec![Giver::new(Giving::Agent("idle".into()), low, 4 * GIB)],
        budget: Some(capacity::Budget {
            free: 2 * GIB,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only: 0,
        }),
        ..dynamic(free(2 * GIB))
    };
    let queue = [ranked(
        pooled_job("pooled", 4 * GIB),
        Priority::URGENT,
        Tier::New,
    )];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(pass.admitted, ["pooled"]);
    assert_eq!(pass.displacing, ["pooled".into()].into());
}

#[test]
fn a_won_job_its_bid_took_the_idle_machine_s_exception_for_starts_whatever_its_estimate() {
    let new = band(Priority::NORMAL, Tier::New);
    let limits = Limits {
        won: vec![won_job("won", new, 4 * GIB)],
        measured: capacity::Room::Idle { beside: None },
        ..jobs_beside(Vec::new(), (1, None))
    };
    let queue = [job("won", 4 * GIB), job("local", 4 * GIB)];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(pass.admitted, ["won"]);
    assert!(
        matches!(pass.held.get("local"), Some(HeldBy::Booked { .. })),
        "{:?}",
        pass.held
    );
}

const MINUTE: Duration = Duration::from_secs(60);

/// A command expected to use `expected` bytes and to take `runs_for`.
fn timed(id: &str, expected: u64, runs_for: Duration) -> Waiting {
    Waiting {
        work: Work::Measured {
            expected: Some(expected),
            footprint: Some(certain(expected)),
            runs_for: Some(runs_for),
            after_stop: false,
        },
        ..job(id, 0)
    }
}

/// Limits where measured memory leaves `free` bytes beside running builds
/// that each hold their bytes until their predicted end.
fn beside_running(free: u64, running: &[(u64, Option<Duration>)]) -> Limits {
    use crate::queue::timeline::End;
    let running = (running.iter())
        .map(|(holds, ends_in)| crate::queue::timeline::Running {
            margin: 0,
            holds: *holds,
            end: ends_in.map_or(End::Unknown, End::In),
        })
        .collect();
    Limits {
        timeline: Timeline {
            now: UnixTime::from_seconds(1_000),
            swap: 0,
            running,
        },
        ..dynamic(self::free(free))
    }
}

fn at(after: Duration) -> Option<UnixTime> {
    Some(UnixTime::from_seconds(1_000) + after)
}

#[test]
fn the_highest_ranked_build_waiting_for_memory_books_the_end_that_frees_it() {
    let limits = beside_running(4 * GIB, &[(8 * GIB, Some(10 * MINUTE))]);

    let held = held(&[], &[command("big", 10 * GIB)], &limits);

    let booked = HeldBy::Booked {
        needed: 10 * GIB,
        left: 4 * GIB,
        whole_machine: false,
        at: at(10 * MINUTE),
    };
    assert_eq!(held, [("big".into(), booked)]);
}

#[test]
fn a_short_command_passes_a_waiting_build_and_a_long_one_does_not() {
    // The big build starts once the running one ends in 10 minutes, with
    // 2 GiB beside it.
    let limits = beside_running(4 * GIB, &[(8 * GIB, Some(10 * MINUTE))]);
    let waiting = [
        command("big", 10 * GIB),
        timed("long", 3 * GIB, 30 * MINUTE),
        timed("short", 3 * GIB, 5 * MINUTE),
    ];

    let pass = super::admit(&[], &waiting, &limits, false);

    assert_eq!(pass.admitted, ["short"]);
    let behind = HeldBy::BehindBooking {
        booked: at(10 * MINUTE),
        ends: at(30 * MINUTE),
    };
    assert_eq!(pass.held.get("long"), Some(&behind));
}

#[test]
fn a_build_that_fits_beside_the_booking_passes_whatever_its_length() {
    let limits = beside_running(4 * GIB, &[(8 * GIB, Some(10 * MINUTE))]);
    let waiting = [
        command("big", 10 * GIB),
        command("beside", GIB),
        command("past", 2 * GIB),
    ];

    let pass = super::admit(&[], &waiting, &limits, false);

    assert_eq!(pass.admitted, ["beside"], "{:?}", pass.held);
    let behind = HeldBy::BehindBooking {
        booked: at(10 * MINUTE),
        ends: None,
    };
    assert_eq!(pass.held.get("past"), Some(&behind));
}

#[test]
fn nothing_passes_a_build_booked_past_a_running_build_of_unknown_length() {
    let limits = beside_running(4 * GIB, &[(8 * GIB, None)]);
    let waiting = [command("big", 10 * GIB), timed("short", GIB, MINUTE)];

    let pass = super::admit(&[], &waiting, &limits, false);

    assert!(pass.admitted.is_empty(), "{:?}", pass.admitted);
    let booked = HeldBy::Booked {
        needed: 10 * GIB,
        left: 4 * GIB,
        whole_machine: false,
        at: None,
    };
    assert_eq!(pass.held.get("big"), Some(&booked));
}

#[test]
fn a_job_passes_a_waiting_build_only_as_a_command_does() {
    let limits = beside_running(4 * GIB, &[(8 * GIB, Some(10 * MINUTE))]);
    let timed_job = |id: &str, runs_for: Duration| {
        let mut cost = capacity::JobCost::counted_at(3 * GIB);
        if let Some(estimate) = cost.estimate.as_mut() {
            estimate.duration = Some(shoal_protocol::runs::ExpectedDuration {
                seconds: runs_for.as_secs(),
                margin: 0,
                source: shoal_protocol::runs::EstimateSource::Own,
                errors: shoal_protocol::runs::EstimateSource::Own,
            });
        }
        Waiting {
            work: Work::Job { cost },
            ..job(id, 0)
        }
    };
    let waiting = [
        command("big", 10 * GIB),
        timed_job("long", 30 * MINUTE),
        timed_job("short", 5 * MINUTE),
    ];

    assert_eq!(admit(&[], &waiting, &limits, false), ["short"]);
}

/// A heavy agent's launch.
fn launch(id: &str) -> Waiting {
    Waiting {
        work: Work::Launch { at_once: false },
        ..job(id, 0)
    }
}

/// A restore of a stopped agent.
fn restore(id: &str) -> Waiting {
    Waiting {
        work: Work::Restore {
            holds_slot: false,
            wake: Wake::Slot,
        },
        ..job(id, 0)
    }
}

/// A CI job expected to use `memory` and to take `runs_for`.
fn timed_job(id: &str, memory: u64, runs_for: Duration) -> Waiting {
    let mut cost = capacity::JobCost::counted_at(memory);
    if let Some(estimate) = cost.estimate.as_mut() {
        estimate.duration = Some(shoal_protocol::runs::ExpectedDuration {
            seconds: runs_for.as_secs(),
            margin: 0,
            source: shoal_protocol::runs::EstimateSource::Own,
            errors: shoal_protocol::runs::EstimateSource::Own,
        });
    }
    Waiting {
        work: Work::Job { cost },
        ..job(id, 0)
    }
}

#[test]
fn a_job_beside_a_booked_job_leaves_it_the_only_job_slot() {
    // One job may run: a long job beside the booked one would still hold
    // that slot when the command it waits for ends.
    let limits = Limits {
        jobs: JobLimits {
            fixed: Some(1),
            ..JobLimits::default()
        },
        ..beside_running(4 * GIB, &[(8 * GIB, Some(10 * MINUTE))])
    };
    let waiting = [
        timed_job("head", 10 * GIB, 30 * MINUTE),
        timed_job("long", GIB, 30 * MINUTE),
        timed_job("short", GIB, 5 * MINUTE),
    ];

    let pass = super::admit(&[], &waiting, &limits, false);

    assert_eq!(pass.admitted, ["short"]);
    let behind = HeldBy::BehindBooking {
        booked: at(10 * MINUTE),
        ends: at(30 * MINUTE),
    };
    assert_eq!(pass.held.get("long"), Some(&behind));
    // A command beside it takes no job slot.
    let command = [
        timed_job("head", 10 * GIB, 30 * MINUTE),
        command("beside", GIB),
    ];
    assert_eq!(admit(&[], &command, &limits, false), ["beside"]);
}

#[test]
fn a_job_beside_a_booked_job_leaves_it_the_cpu_under_dynamic_jobs() {
    // Under `dynamic`, a job beside the booked one would hold it back for
    // the busy CPU when the command it waits for ends.
    let limits = Limits {
        jobs: JobLimits {
            cpu: Some(capacity::Cpu {
                busy: Some(10.0),
                level: 80,
            }),
            ..JobLimits::default()
        },
        ..beside_running(4 * GIB, &[(8 * GIB, Some(10 * MINUTE))])
    };
    let waiting = [
        timed_job("head", 10 * GIB, 30 * MINUTE),
        timed_job("long", GIB, 30 * MINUTE),
        timed_job("short", GIB, 5 * MINUTE),
    ];

    let pass = super::admit(&[], &waiting, &limits, false);

    assert_eq!(pass.admitted, ["short"]);
    let behind = HeldBy::BehindBooking {
        booked: at(10 * MINUTE),
        ends: at(30 * MINUTE),
    };
    assert_eq!(pass.held.get("long"), Some(&behind));
}

#[test]
fn a_build_above_the_machine_waits_for_the_machine_rather_than_its_estimate() {
    // The work may use 11 GiB in all: the first end frees 12 GiB, enough
    // for it, though its 100 GiB estimate would wait for every build.
    let limits = Limits {
        cap: MachineCap::at(11 * GIB),
        ..beside_running(
            4 * GIB,
            &[(8 * GIB, Some(10 * MINUTE)), (8 * GIB, Some(20 * MINUTE))],
        )
    };

    let held = held(&[], &[command("huge", 100 * GIB)], &limits);

    let booked = HeldBy::Booked {
        needed: 11 * GIB,
        left: 4 * GIB,
        at: at(10 * MINUTE),
        whole_machine: true,
    };
    assert_eq!(held, [("huge".into(), booked)]);
}

#[test]
fn a_build_above_the_machine_claims_only_the_machine() {
    let limits = Limits {
        budget: Some(capacity::Budget {
            free: 20 * GIB,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only: 0,
        }),
        cap: MachineCap::at(16 * GIB),
        ..dynamic(free(20 * GIB))
    };

    let pass = super::admit(&[], &[command("huge", 100 * GIB)], &limits, false);

    assert_eq!(pass.admitted, ["huge"]);
}

#[test]
fn the_first_build_above_the_machine_starts_whatever_is_left() {
    let limits = Limits {
        measured: capacity::Room::Idle { beside: None },
        cap: MachineCap::at(16 * GIB),
        ..one_gib_beside(Vec::new())
    };

    let pass = super::admit(&[], &[job("huge", 100 * GIB)], &limits, false);

    assert_eq!(pass.admitted, ["huge"]);
}

#[test]
fn a_won_job_above_the_machine_claims_what_its_work_may_use() {
    let new = band(Priority::NORMAL, Tier::New);
    let urgent = band(Priority::URGENT, Tier::New);
    let givers = vec![
        command_giver("large", new, 16 * GIB),
        command_giver("small", new, 4 * GIB),
    ];
    let limits = Limits {
        won: vec![won_job("won", urgent, 100 * GIB)],
        cap: MachineCap::at(16 * GIB),
        ..jobs_beside(givers, (1, None))
    };

    let pass = super::admit(&[], &[], &limits, false);

    assert_eq!(displaced(&pass), [Giving::Run("large".into())]);
}

/// The launch or restore that a won hand-over's import queues takes the
/// slot its claim holds, and waits as a won start does while memory is
/// critical.
#[test]
fn a_won_hand_over_s_agent_takes_its_claimed_slot_and_honors_pressure() {
    let restore = Work::Restore {
        holds_slot: false,
        wake: Wake::Slot,
    };
    // A carried launch queues again as a failed setup's does.
    for carried in [Work::Launch { at_once: false }, restore] {
        let mut queue = waiting(&[("other", "a"), ("won", "a")]);
        queue[1].work = carried;
        let mut limits = dynamic(free(10 * GIB));
        limits.won.push(won_start("won", queue[1].band));
        let occupied = [RepositoryId::from("a")];
        assert_eq!(
            admit(&occupied, &queue, &limits, false),
            ["won"],
            "{carried:?}"
        );
        limits.room = capacity::AgentRoom::Held(HeldBy::Pressure);
        let started = admit(&occupied, &queue, &limits, false);
        assert!(started.is_empty(), "{carried:?}: {started:?}");
    }
}

/// A running command under a jobserver, ranked in `band`, beside a CI job
/// of normal priority that waits for memory: the job books its start, and
/// the command grows past that booking only where it ranks with the job or
/// above it.
fn grants_beside_a_waiting_job(band: Band) -> Vec<(concurrency::Build, u32)> {
    let command = concurrency::Build::Run("command".into());
    let controlled = concurrency::Controlled {
        per_job: concurrency::PerJob::flat(GIB, 0, 0),
        jobserver: true,
        granted: 0,
        reported: shoal_protocol::runs::Tokens::default(),
        at_start: 0,
        young_jobs: 0,
        using: GIB,
        ends_in: None,
    };
    let jobs_of_builds = concurrency::JobsOfBuilds {
        bands: HashMap::from([(command.clone(), band)]),
        token_cap: 15,
        ..concurrency::JobsOfBuilds::new(
            vec![(command, controlled)],
            (concurrency::Memory::Healthy, Vec::new()),
        )
    };
    let limits = Limits {
        budget: Some(capacity::Budget {
            free: 8 * GIB,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only: 0,
        }),
        jobs_of_builds,
        ..dynamic(free(8 * GIB))
    };
    let waiting = ranked(job("rust", 20 * GIB), Priority::NORMAL, Tier::Finishing);
    let pass = super::admit(&[], &[waiting], &limits, false);
    assert!(pass.admitted.is_empty());
    pass.grants.tokens
}

#[test]
fn a_pass_grows_only_the_running_builds_that_rank_with_the_booked_one_or_above() {
    let grown = [(concurrency::Build::Run("command".into()), 1)];
    assert_eq!(
        grants_beside_a_waiting_job(band(Priority::URGENT, Tier::Finishing)),
        grown
    );
    assert_eq!(
        grants_beside_a_waiting_job(band(Priority::NORMAL, Tier::Finishing)),
        grown
    );
    assert!(grants_beside_a_waiting_job(band(Priority::LOW, Tier::Finishing)).is_empty());
}

/// Running margins of 4 and 3 GiB pool into 5 GiB, beside which a waiting
/// job's 4 GiB margin adds 1.4 GiB now. Once the 4 GiB build ends at the
/// booking, the pool is 3 GiB, beside which it adds 2 GiB: the booking
/// counts it whole, so it leaves no spare that a build beside it would take
/// from the booked job.
#[test]
fn a_booking_counts_the_booked_build_at_its_whole_margin() {
    let running = |holds, margin, minutes: u64| crate::queue::timeline::Running {
        holds,
        margin,
        end: crate::queue::timeline::End::In(Duration::from_secs(minutes * 60)),
    };
    let limits = Limits {
        budget: Some(capacity::Budget {
            free: 6 * GIB,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only: 0,
        }),
        margin_pool: capacity::pooled_margin([4 * GIB, 3 * GIB]),
        timeline: Timeline {
            running: vec![running(8 * GIB, 4 * GIB, 5), running(6 * GIB, 3 * GIB, 60)],
            ..Timeline::default()
        },
        ..dynamic(free(6 * GIB))
    };
    let queue = [
        noisy_job("head", 6 * GIB, 4 * GIB),
        command("beside", 3 * GIB),
    ];
    let pass = super::admit(&[], &queue, &limits, false);
    assert!(pass.admitted.is_empty(), "{:?}", pass.admitted);
    let held = pass.held.get(&QueueEntryId::from("beside"));
    assert!(
        matches!(held, Some(HeldBy::BehindBooking { .. })),
        "{held:?}"
    );
}

/// A pooled job of a 6 GiB median and a 4 GiB margin bids at 8 GiB beside
/// running builds whose margins pool to 3 GiB. Once the hub grants it, its
/// claim counts it as its bid did, so 9 GiB free lets it start.
#[test]
fn a_won_job_claims_what_it_bid_beside_the_running_builds_pool() {
    let new = band(Priority::NORMAL, Tier::New);
    let noisy = |id| noisy_job(id, 6 * GIB, 4 * GIB);
    let Work::Job { cost } = noisy("won").work else {
        unreachable!("a noisy job is a job");
    };
    let limits = Limits {
        won: vec![Won {
            job: Some(cost),
            ..won_start("won", new)
        }],
        margin_pool: 3 * GIB,
        budget: Some(capacity::Budget {
            free: 9 * GIB,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only: 0,
        }),
        ..dynamic(free(9 * GIB))
    };
    let pass = super::admit(&[], &[noisy("won")], &limits, false);
    assert_eq!(pass.admitted, ["won"], "{:?}", pass.held);
}

/// A long command the pass starts joins the running builds' pool, so the
/// running build's end, at the head's booking, releases less of it: the
/// booking counts that, and leaves no spare that a 2 GiB build beside it
/// would take from the head.
#[test]
fn a_booking_counts_the_builds_the_pass_started_in_the_pool() {
    let hours = Duration::from_secs(10 * 60 * 60);
    let measured = |id, (whole, central)| Waiting {
        work: Work::Measured {
            expected: Some(whole),
            footprint: Some(capacity::Footprint { whole, central }),
            runs_for: Some(hours),
            after_stop: false,
        },
        ..job(id, 0)
    };
    let limits = Limits {
        budget: Some(capacity::Budget {
            free: 6 * GIB,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only: 0,
        }),
        margin_pool: 3 * GIB,
        timeline: Timeline {
            running: vec![crate::queue::timeline::Running {
                holds: 4 * GIB,
                margin: 3 * GIB,
                end: crate::queue::timeline::End::In(Duration::from_secs(5 * 60)),
            }],
            ..Timeline::default()
        },
        ..dynamic(free(6 * GIB))
    };
    let queue = [
        measured("long", (5 * GIB, GIB)),
        measured("head", (4 * GIB, 4 * GIB)),
        measured("beside", (2 * GIB, 2 * GIB)),
    ];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(pass.admitted, ["long"]);
    let held = pass.held.get(&QueueEntryId::from("beside"));
    assert!(
        matches!(held, Some(HeldBy::BehindBooking { .. })),
        "{held:?}"
    );
}

/// A running command of the head's band holds 1 GiB beside an unused
/// 6 GiB margin, the running builds' whole pool, and keeps it. The head
/// needs 3 GiB beside a 6 GiB margin: beside that command's margin it needs
/// about 5.5 GiB, and its booking at that command's end counts it whole, at
/// 9 GiB, which leaves room beside it for a 1.5 GiB build.
#[test]
fn a_booking_behind_a_giver_of_its_band_counts_the_head_whole() {
    let same = band(Priority::default(), Tier::New);
    let giver = Giver {
        margin: 6 * GIB,
        ..command_giver("running", same, GIB)
    };
    let limits = Limits {
        budget: Some(capacity::Budget {
            free: 4 * GIB,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only: 0,
        }),
        givers: vec![giver],
        margin_pool: 6 * GIB,
        timeline: Timeline {
            running: vec![crate::queue::timeline::Running {
                holds: 7 * GIB,
                margin: 6 * GIB,
                end: crate::queue::timeline::End::In(Duration::from_secs(600)),
            }],
            ..Timeline::default()
        },
        ..dynamic(free(4 * GIB))
    };
    let head = Waiting {
        work: Work::Measured {
            expected: Some(9 * GIB),
            footprint: Some(capacity::Footprint {
                whole: 9 * GIB,
                central: 3 * GIB,
            }),
            runs_for: None,
            after_stop: false,
        },
        ..job("head", 0)
    };
    let queue = [head, command("beside", 3 * GIB / 2)];
    let pass = super::admit(&[], &queue, &limits, false);
    assert_eq!(pass.admitted, ["beside"], "{:?}", pass.held);
    let held = pass.held.get(&QueueEntryId::from("head"));
    assert!(
        matches!(held, Some(HeldBy::Booked { needed, .. }) if *needed < 6 * GIB),
        "{held:?}"
    );
}

#[test]
fn running_work_frees_nothing_ahead_its_reservations_pass_free_memory_by() {
    // Running work reserves 9 GiB more than is free, and its curves leave
    // 10 GiB of that unused ahead: 1 GiB is left, short of a 4 GiB command.
    let short = Limits {
        relief: shoal_curves::Profile::flat(10 * GIB),
        ..dynamic(capacity::Room::Free {
            memory: 0,
            deficit: 9 * GIB,
            unestimated: 2 * GIB,
        })
    };
    let queue = [command("next", 4 * GIB)];
    assert!(admit(&[], &queue, &short, false).is_empty());
    let ample = Limits {
        relief: shoal_curves::Profile::flat(10 * GIB),
        ..dynamic(free(0))
    };
    assert_eq!(admit(&[], &queue, &ample, false), ["next"]);
}

#[test]
fn a_predicted_command_counts_its_margin_in_every_step() {
    // Its key's runs hold 4 GiB, then nothing; its 2 GiB margin stays.
    let predicted = |room: u64| Limits {
        profiles: [("next".into(), shoal_curves::Profile::new(vec![4 * GIB], 0))].into(),
        ..dynamic(free(room))
    };
    let next = Waiting {
        work: Work::Measured {
            expected: Some(6 * GIB),
            footprint: Some(capacity::Footprint {
                whole: 6 * GIB,
                central: 4 * GIB,
            }),
            runs_for: None,
            after_stop: false,
        },
        ..job("next", 0)
    };
    let queue = [next];
    assert!(admit(&[], &queue, &predicted(5 * GIB), false).is_empty());
    assert_eq!(admit(&[], &queue, &predicted(7 * GIB), false), ["next"]);
}

/// The settings of a machine under `load`, its other settings left out.
fn under(load: &str) -> config::machine::Machine {
    serde_json::from_value(serde_json::json!({ "load": load })).unwrap()
}

#[test]
fn swap_covers_the_margins_and_full_lends_the_rest_of_its_margin_to_builds() {
    // (load, free swap, pooled margins, central reservations)
    // -> (covered, lent to builds, planned overrun), in GiB.
    let cases = [
        (("light", 8, 4, 6), (0, 0, 0)),
        (("balanced", 8, 0, 0), (0, 0, 0)),
        (("balanced", 8, 4, 0), (4, 0, 0)),
        (("balanced", 2, 4, 0), (2, 0, 0)),
        (("balanced", 8, 4, 6), (4, 0, 0)),
        (("full", 8, 0, 0), (0, 0, 8)),
        (("full", 8, 3, 0), (3, 0, 5)),
        (("full", 2, 4, 0), (2, 0, 0)),
        (("full", 8, 3, 2), (3, 2, 3)),
        (("full", 8, 3, 6), (3, 5, 0)),
    ];
    for ((load, free, margins, central), expected) in cases {
        let machine = under(load);
        let swap = SwapCover {
            plans: true,
            free: free * GIB,
            reserved: Reserved {
                margins: margins * GIB,
                central: central * GIB,
            },
        };
        let covered = covered_reserve(&machine, swap);
        let lent = lent_to_builds(&machine, swap);
        let planned = planned_overrun(&machine, swap, lent).bytes;
        let figures = (covered / GIB, lent / GIB, planned / GIB);
        assert_eq!(figures, expected, "{load}: {swap:?}");
    }
}

#[test]
fn swap_that_hurt_holds_margins_but_no_planned_work() {
    let machine = under("full");
    let swap = SwapCover {
        free: 8 * GIB,
        plans: false,
        reserved: Reserved {
            margins: 3 * GIB,
            central: 2 * GIB,
        },
    };
    assert_eq!(covered_reserve(&machine, swap), 3 * GIB);
    assert_eq!(lent_to_builds(&machine, swap), 0);
    assert_eq!(planned_overrun(&machine, swap, 0).bytes, 0);
}

mod recorded;

#[test]
fn a_pooled_job_bids_on_the_bytes_only_builds_may_claim() {
    let new = band(Priority::NORMAL, Tier::New);
    let beside = |builds_only| Limits {
        budget: Some(capacity::Budget {
            free: GIB,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only,
        }),
        measured: free(GIB + builds_only),
        ..one_gib_beside(vec![command_giver("build", new, 4 * GIB)])
    };
    let queue = [ranked(
        pooled_job("pooled", 3 * GIB),
        Priority::URGENT,
        Tier::New,
    )];
    let bid = |builds_only| super::admit(&[], &queue, &beside(builds_only), false);

    assert_eq!(bid(0).displacing, ["pooled".into()].into());
    let pass = bid(3 * GIB);
    assert_eq!(pass.admitted, ["pooled"], "{:?}", pass.held);
    assert!(pass.displacing.is_empty(), "{:?}", pass.displacing);
}
