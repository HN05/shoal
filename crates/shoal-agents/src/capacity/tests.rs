use super::*;

const GIB: u64 = 1 << 30;

fn sample(memory_room: u64) -> HostSample {
    HostSample {
        memory: MemoryState::Healthy,
        memory_room: Some(memory_room),
        disk: None,
        outside_room: None,
        reserve_short: 0,
        lent: Lent::default(),
        paced: true,
    }
}

fn running(age: Duration, memory: Option<u64>) -> Activity {
    Activity::Running { age, memory }
}

/// A job admitted `age` ago, expected to use `expected` and using `used`.
fn job(age: Duration, expected: Option<u64>, used: Option<u64>) -> Activity {
    Activity::Job {
        age,
        cost: expected.map_or(JobCost::default(), JobCost::counted_at),
        memory: used,
        outlasting: Some(0),
    }
}

const MINUTE: Duration = Duration::from_secs(60);

/// A sample whose fullest filesystem has `free` bytes.
fn on_disk(free: u64, memory_room: u64) -> HostSample {
    HostSample {
        disk: Some(DiskFree {
            path: PathBuf::from("/workspaces"),
            free,
        }),
        ..sample(memory_room)
    }
}

#[test]
fn the_fullest_filesystem_holds_and_a_failed_read_holds_nothing() {
    let state = Path::new("/state");
    let workspace = Path::new("/external/workspace");
    let paths = [state, workspace];
    let read = |path: &Path, free| {
        Some(DiskFree {
            path: path.to_path_buf(),
            free,
        })
    };
    assert_eq!(
        least_free(&paths, |path| Ok(if path == state { 100 } else { 1 })),
        read(workspace, 1),
    );
    for error in [
        std::io::ErrorKind::PermissionDenied,
        std::io::ErrorKind::NotFound,
    ] {
        let failing = |path: &Path| match path == state {
            true => Ok(100),
            false => Err(error.into()),
        };
        assert_eq!(least_free(&paths, failing), read(state, 100));
    }
    assert_eq!(
        least_free(&paths, |_| Err(std::io::ErrorKind::Other.into())),
        None,
    );
    let mut settings = Overload::default();
    settings.disk.enabled = false;
    assert_eq!(least_disk(&HostReadings::fixed(), &paths, &settings), None);
}

#[test]
fn low_disk_holds_a_command_and_critical_disk_an_idle_machine_but_an_unread_one_nothing() {
    let settings = Overload::default();
    let (warning, stop) = (
        settings.warning.disk_free_bytes(),
        settings.disk.stop_free_bytes(),
    );
    let one = Agents::count([running(SETTLES_IN, Some(GIB))]);
    assert_eq!(
        measured_room(&on_disk(warning - 1, 20 * GIB), one, &settings),
        Room::Held(HeldBy::Disk)
    );
    // Below the stop level, disk holds even an idle machine.
    assert_eq!(
        measured_room(&on_disk(stop - 1, 20 * GIB), Agents::default(), &settings),
        Room::Held(HeldBy::Disk)
    );
    // Without a reading, disk holds nothing.
    assert_eq!(
        measured_room(&sample(20 * GIB), one, &settings).fits_measured(Some(GIB)),
        Ok(())
    );
}

#[test]
fn disk_holds_starts_beside_work_below_32_gib_or_the_configured_warning() {
    let one = Agents::count([running(SETTLES_IN, Some(GIB))]);
    let configured =
        shoal_core::test_support::global_config("[machine.overload.warning]\ndisk_free_gib = 8\n");
    for (settings, warning) in [
        (Overload::default(), 32 * GIB),
        (configured.machine.overload, 8 * GIB),
    ] {
        let unread = measured_room(&sample(20 * GIB), one, &settings);
        assert_eq!(
            measured_room(&on_disk(warning, 20 * GIB), one, &settings),
            unread
        );
        assert_eq!(
            measured_room(&on_disk(warning - 1, 20 * GIB), one, &settings),
            Room::Held(HeldBy::Disk)
        );
    }
}

#[test]
fn slots_count_by_how_far_their_memory_shows() {
    assert_eq!(
        Agents::count([
            Activity::Starting(MINUTE * 5),
            running(MINUTE, Some(GIB)),
            running(SETTLES_IN, Some(3 * GIB)),
            running(SETTLES_IN, None),
            job(MINUTE, Some(GIB), None),
            job(MINUTE, None, Some(GIB)),
            job(SETTLES_IN, Some(GIB), Some(GIB / 2)),
            Activity::Stopped,
            // A command holds no slot and staggers nothing.
            Activity::Measured {
                expected: Some(4 * GIB),
                margin: GIB,
                using: GIB,
            },
        ]),
        Agents {
            total: 8,
            active: 4,
            jobs: 3,
            granted_jobs: 0,
            settled_memory: 3 * GIB,
            measured: 1,
            // 1 GiB, then 3 GiB a starting agent counts at less the 1 GiB
            // used, then half of 1 GiB.
            job_reservation: GIB + 2 * GIB + GIB / 2,
            commands: 1,
            // 3 GiB left, the last of it its margin's.
            command_reservation: 2 * GIB,
            margin_reserve: GIB,
            newest: Some(MINUTE),
        }
    );
    assert_eq!(Agents::count([Activity::Stopped]).newest, None);
}

#[test]
fn an_agent_reserves_nothing_and_a_build_without_an_estimate_counts_at_the_settled_average() {
    let settings = Overload::default();
    let room = |activities: &[Activity]| {
        free_room(&sample(20 * GIB), Agents::count(activities.iter().copied()))
    };
    let free = |memory, unestimated| Room::Free {
        memory,
        deficit: 0,
        unestimated,
    };
    // Before any agent has settled, the build counts at 2 GiB.
    assert_eq!(room(&[Activity::Starting(MINUTE)]), free(20 * GIB, 2 * GIB));
    // Settled agents set it: their workspaces' average, here 4 GiB.
    let learned = [
        running(SETTLES_IN, Some(3 * GIB)),
        running(SETTLES_IN, Some(5 * GIB)),
        running(MINUTE, None),
    ];
    assert_eq!(room(&learned), free(20 * GIB, 4 * GIB));
    // It counts at 1 GiB at least.
    let small = [running(SETTLES_IN, Some(GIB / 10)), running(MINUTE, None)];
    assert_eq!(room(&small), free(20 * GIB, GIB));
    // A job without earlier runs reserves as much, one with them what they
    // reached.
    let jobs = [job(MINUTE, None, None), job(MINUTE, Some(3 * GIB), None)];
    assert_eq!(room(&jobs), free(15 * GIB, 2 * GIB));
    assert_eq!(
        measured_room(&sample(20 * GIB), Agents::count(jobs), &settings),
        free(15 * GIB, 2 * GIB)
    );
}

#[test]
fn a_running_job_reserves_what_it_has_yet_to_use_until_it_ends() {
    let settings = Overload::default();
    let cost = JobCost::counted_at(6 * GIB);
    let agents = |used| Agents::count([job(SETTLES_IN * 5, Some(6 * GIB), used)]);
    // Long past its start, a job using 2 GiB of its 6 reserves the other 4,
    // which holds a job that would fit without them.
    assert_eq!(
        measured_room(&sample(9 * GIB), agents(Some(2 * GIB)), &settings).fits_job(cost),
        Err(Some(HeldBy::Memory {
            needed: 6 * GIB,
            left: 5 * GIB,
            whole_machine: false,
        }))
    );
    assert_eq!(
        measured_room(&sample(11 * GIB), agents(Some(2 * GIB)), &settings).fits_job(cost),
        Ok(())
    );
    // Before its first usage sample it reserves the whole of it.
    assert_eq!(
        measured_room(&sample(12 * GIB), agents(None), &settings).fits_job(cost),
        Err(Some(HeldBy::Memory {
            needed: 6 * GIB,
            left: 6 * GIB,
            whole_machine: false,
        }))
    );
    // Using its expected peak or more, it reserves nothing.
    for used in [6 * GIB, 7 * GIB] {
        assert_eq!(
            measured_room(&sample(7 * GIB), agents(Some(used)), &settings).fits_job(cost),
            Ok(())
        );
    }
}

#[test]
fn a_job_without_runs_reserves_the_settled_average_less_its_use() {
    let settings = Overload::default();
    // Settled agents set its count at 4 GiB; the job uses 1 GiB.
    let agents = Agents::count([
        running(SETTLES_IN, Some(4 * GIB)),
        job(SETTLES_IN * 5, None, Some(GIB)),
    ]);
    assert_eq!(
        measured_room(&sample(20 * GIB), agents, &settings),
        Room::Free {
            memory: 17 * GIB,
            deficit: 0,
            unestimated: 4 * GIB,
        }
    );
}

#[test]
fn a_job_beside_running_ones_waits_for_a_busy_cpu_and_the_first_never_does() {
    let cpu = |busy| Cpu { busy, level: 95 };
    for busy in [None, Some(0.0), Some(100.0)] {
        assert_eq!(cpu(busy).fits_job(0), Ok(()));
    }
    assert_eq!(cpu(Some(94.9)).fits_job(1), Ok(()));
    for (busy, running) in [(97.5, 1), (95.0, 2)] {
        assert_eq!(
            cpu(Some(busy)).fits_job(running),
            Err(HeldBy::Cpu {
                busy: busy as u8,
                level: 95,
            })
        );
    }
    assert_eq!(
        cpu(None).fits_job(1),
        Err(HeldBy::Reading {
            reading: MissingReading::Cpu,
        })
    );
}

#[test]
fn an_agent_starts_whatever_memory_is_left() {
    let settings = Overload::default();
    let building = Activity::Measured {
        expected: Some(12 * GIB),
        margin: 0,
        using: GIB,
    };
    let beside = Agents::count([running(SETTLES_IN, Some(8 * GIB)), building]);
    for memory in [MemoryState::Healthy, MemoryState::Unhealthy] {
        for left in [0, GIB / 2, 20 * GIB] {
            let sample = HostSample {
                memory,
                ..sample(left)
            };
            for agents in [beside, Agents::default()] {
                assert_eq!(
                    agent_room(&sample, agents, &settings),
                    AgentRoom::Open,
                    "{memory:?} with {left} bytes left"
                );
            }
        }
    }
}

#[test]
fn critical_memory_missing_readings_low_disk_and_the_stagger_hold_an_agent() {
    let settings = Overload::default();
    let one = Agents::count([running(SETTLES_IN, Some(GIB))]);
    let reading = |memory| HostSample {
        memory,
        ..sample(20 * GIB)
    };
    let warning = settings.warning.disk_free_bytes();
    let stop = settings.disk.stop_free_bytes();
    let low_disk = on_disk(warning - 1, 20 * GIB);
    // Even on an idle machine, but for low disk above its stop level.
    for (sample, held) in [
        (reading(MemoryState::Critical), HeldBy::Pressure),
        (
            reading(MemoryState::Unavailable(MissingReading::Memory)),
            HeldBy::Reading {
                reading: MissingReading::Memory,
            },
        ),
        (
            reading(MemoryState::Unavailable(MissingReading::WorkMemory)),
            HeldBy::Reading {
                reading: MissingReading::WorkMemory,
            },
        ),
        (on_disk(stop - 1, 20 * GIB), HeldBy::Disk),
    ] {
        for agents in [one, Agents::default()] {
            let room = agent_room(&sample, agents, &settings);
            assert_eq!(room, AgentRoom::Held(held.clone()));
            assert_eq!(room.fits(), Err(Some(held.clone())));
        }
    }
    assert_eq!(
        agent_room(&low_disk, one, &settings),
        AgentRoom::Held(HeldBy::Disk)
    );
    // An idle machine starts one there; stopped agents run nothing.
    for idle in [Agents::default(), Agents::count([Activity::Stopped])] {
        let room = agent_room(&low_disk, idle, &settings);
        assert_eq!(room, AgentRoom::OneOnly);
        assert_eq!(room.fits(), Ok(()));
        assert_eq!(room.after_start(), AgentRoom::Staggered);
    }
    // A start just now holds the next without a reason to report.
    let recent = Agents::count([job(Duration::from_secs(1), None, None)]);
    let room = agent_room(&sample(20 * GIB), recent, &settings);
    assert_eq!(room, AgentRoom::Staggered);
    assert_eq!(room.fits(), Err(None));
}

#[test]
fn memory_stall_holds_starts_as_memory_in_use_does() {
    let calm = load::MemoryPressure {
        critical: None,
        stalled: None,
        warning: false,
        safe: true,
    };
    // Stall that has yet to hold stops nothing, but starts nothing either,
    // even on an idle machine.
    let stalled = load::MemoryPressure {
        stalled: Some(shoal_protocol::test_support::pressure::FULL_STALL),
        ..calm
    };
    assert_eq!(memory_state(stalled), MemoryState::Critical);
    let settings = Overload::default();
    let idle = HostSample {
        memory: memory_state(stalled),
        ..sample(u64::MAX)
    };
    assert_eq!(
        agent_room(&idle, Agents::default(), &settings),
        AgentRoom::Held(HeldBy::Pressure)
    );
    assert_eq!(
        measured_room(&idle, Agents::default(), &settings),
        Room::Held(HeldBy::Pressure)
    );
    let warning = load::MemoryPressure {
        warning: true,
        safe: false,
        ..calm
    };
    assert_eq!(memory_state(warning), MemoryState::Unhealthy);
    assert_eq!(memory_state(calm), MemoryState::Healthy);
}

#[test]
fn a_build_stays_held_after_a_warning_until_memory_is_safe() {
    let settings = Overload::default();
    let one = Agents::count([running(SETTLES_IN, Some(GIB))]);
    let admits = |pressure| {
        let sample = HostSample {
            memory: memory_state(pressure),
            ..sample(20 * GIB)
        };
        measured_room(&sample, one, &settings)
            .fits_measured(Some(GIB))
            .is_ok()
    };
    let calm = load::MemoryPressure {
        critical: None,
        stalled: None,
        warning: false,
        safe: true,
    };
    let warning = load::MemoryPressure {
        warning: true,
        safe: false,
        ..calm
    };
    assert!(!admits(warning));
    // One quiet sample, while the one-minute average stays past recovery.
    let quiet = load::MemoryPressure {
        safe: false,
        ..calm
    };
    assert!(!admits(quiet));
    // A burst that warns before the one-minute average has risen.
    let burst = load::MemoryPressure {
        warning: true,
        ..calm
    };
    assert!(!admits(burst));
    assert!(admits(calm));
}

#[test]
fn work_under_a_limit_has_the_room_its_limit_leaves() {
    let settings = Overload::default();
    let gib = |count: u64| count << 30;
    let pressure = load::MemoryPressure {
        critical: None,
        stalled: None,
        warning: false,
        safe: true,
    };
    let machine = load::Memory {
        total: gib(100),
        available: gib(90),
    };
    let reading = |work| load::MemoryReading {
        memory: machine,
        swap: None,
        stall: None,
        swap_ins: None,
        flow: None,
        work,
        pressure,
        native: None,
    };
    let warning = u64::from(settings.warning.memory_used_percent);
    assert_eq!(
        reading_room(&reading(None), &settings, Reserve::default()),
        gib(100) * warning / 100 - gib(10)
    );
    assert_eq!(
        reading_room(&reading(None), &settings, covered(gib(3))),
        gib(100) * warning / 100 - gib(10) + gib(3),
        "swap on disk that holds the reserve leaves its bytes in RAM"
    );
    let outside = Reserve {
        outside: gib(5),
        ..covered(gib(3))
    };
    assert_eq!(
        reading_room(&reading(None), &settings, outside),
        gib(100) * warning / 100 - gib(10) + gib(3),
        "without a reading of the work, memory outside Shoal keeps no margin"
    );
    let roomy = load::WorkMemory::Read {
        memory: load::Memory {
            total: gib(100),
            available: gib(94),
        },
        in_use: Some(gib(6)),
        stall: None,
        throttled: false,
        flow: None,
    };
    assert_eq!(
        reading_room(&reading(Some(roomy)), &settings, outside),
        gib(100) * warning / 100 - gib(10) + gib(3) - gib(5),
        "the margin of memory outside Shoal stays free in RAM"
    );
    let work = load::Memory {
        total: gib(10),
        available: gib(4),
    };
    assert_eq!(
        reading_room(
            &reading(Some(load::WorkMemory::Read {
                memory: work,
                in_use: Some(gib(6)),
                stall: None,
                throttled: false,
                flow: None,
            })),
            &settings,
            outside,
        ),
        gib(10) * warning / 100 - gib(6),
        "the work's limit counts its swap, so the reserve's swap leaves it nothing"
    );
}

#[test]
fn the_machine_caps_a_build_at_the_least_its_memory_and_the_work_s_limit_hold() {
    let settings = Overload::default();
    let pressure = load::MemoryPressure {
        critical: None,
        stalled: None,
        warning: false,
        safe: true,
    };
    let memory = |total: u64| load::Memory {
        total: total * GIB,
        available: GIB,
    };
    let cap = |work| {
        let reading = load::MemoryReading {
            memory: memory(100),
            swap: None,
            stall: None,
            swap_ins: None,
            flow: None,
            work,
            pressure,
            native: None,
        };
        MemoryRead::Read(Box::new(reading))
            .cap(&settings)
            .memory(u64::MAX)
    };
    let warning = u64::from(settings.warning.memory_used_percent);
    assert_eq!(cap(None), 100 * GIB * warning / 100);
    let limited = load::WorkMemory::Read {
        memory: memory(10),
        in_use: Some(9 * GIB),
        stall: None,
        throttled: false,
        flow: None,
    };
    assert_eq!(cap(Some(limited)), 10 * GIB * warning / 100);
    assert_eq!(MemoryRead::Off.cap(&settings), MachineCap::default());
}

#[test]
fn unread_work_admits_nothing() {
    let machine = load::Memory {
        total: 100 << 30,
        available: 90 << 30,
    };
    let pressure = load::MemoryPressure {
        critical: None,
        stalled: None,
        warning: false,
        safe: true,
    };
    let reading = load::MemoryReading {
        memory: machine,
        swap: None,
        stall: None,
        swap_ins: None,
        flow: None,
        work: Some(load::WorkMemory::Unread),
        pressure,
        native: None,
    };
    assert_eq!(
        reading_memory(&reading, &Overload::default(), Reserve::default()),
        (MemoryState::Unavailable(MissingReading::WorkMemory), None)
    );
}

#[test]
fn starts_are_paced_only_where_a_memory_reading_lags_behind_them() {
    let host = HostReadings::fixed();
    let mut settings = Overload::default();
    let paced = |settings: &Overload| {
        let memory = read_memory(settings, &host, None, 0, None);
        super::sample(&[], settings, (&memory, Reserve::default()), &host).paced
    };
    assert!(!paced(&settings));
    host.lag_behind_starts();
    assert!(paced(&settings));
    settings.memory.enabled = false;
    assert!(!paced(&settings));
}

#[test]
fn without_memory_readings_no_start_waits_for_the_stagger() {
    let mut settings = Overload::default();
    settings.memory.enabled = false;
    let recent = Agents::count([Activity::Starting(Duration::from_secs(1))]);
    let unpaced = HostSample {
        paced: false,
        ..sample(20 * GIB)
    };
    assert_eq!(
        agent_room(&unpaced, recent, &settings),
        AgentRoom::Open,
        "a recent start staggers nothing"
    );
    // No idle exception either, whose first start would hold the rest of the
    // pass.
    for agents in [Agents::default(), recent] {
        let room = measured_room(&sample(20 * GIB), agents, &settings);
        assert!(matches!(room, Room::Free { .. }), "{room:?}");
    }
    // Disk still holds a start beside running work, but not the first.
    let warning = settings.warning.disk_free_bytes();
    let low_disk = HostSample {
        paced: false,
        ..on_disk(warning - 1, 20 * GIB)
    };
    assert_eq!(
        agent_room(&low_disk, recent, &settings),
        AgentRoom::Held(HeldBy::Disk)
    );
    assert_eq!(
        agent_room(&low_disk, Agents::default(), &settings),
        AgentRoom::OneOnly
    );
}

#[test]
fn a_command_waits_for_room_beside_other_commands_but_never_for_the_stagger() {
    let settings = Overload::default();
    let room = |activities: &[Activity]| {
        measured_room(
            &sample(20 * GIB),
            Agents::count(activities.iter().copied()),
            &settings,
        )
    };
    // Agents alone free nothing by its waiting, however recent their start.
    let agents = [
        Activity::Starting(Duration::ZERO),
        running(SETTLES_IN, None),
    ];
    assert_eq!(room(&agents[..]), Room::Idle { beside: None });
    // Unhealthy memory holds back even the first.
    let unhealthy = HostSample {
        memory: MemoryState::Unhealthy,
        ..sample(20 * GIB)
    };
    assert_eq!(
        measured_room(&unhealthy, Agents::count(agents), &settings).fits_measured(Some(GIB)),
        Err(Some(HeldBy::Memory {
            needed: GIB,
            left: 0,
            whole_machine: false,
        }))
    );
    // Low disk holds it back all the same.
    let warning = settings.warning.disk_free_bytes();
    let low_disk = on_disk(warning - 1, 20 * GIB);
    assert_eq!(
        measured_room(&low_disk, Agents::count(agents), &settings),
        Room::Held(HeldBy::Disk)
    );
    let building = Activity::Measured {
        expected: Some(12 * GIB),
        margin: 0,
        using: 4 * GIB,
    };
    assert_eq!(
        room(&[Activity::Starting(Duration::ZERO), building]),
        Room::Free {
            memory: 12 * GIB,
            deficit: 0,
            unestimated: 2 * GIB,
        }
    );
}

#[test]
fn a_pooled_start_reserves_no_memory() {
    let settings = Overload::default();
    let pooled = Agents::count([Activity::Pooled]);
    let budget = budget(&sample(20 * GIB), pooled, &settings).unwrap();
    assert_eq!(budget.free, 20 * GIB);
}

#[test]
fn observing_a_reservation_never_restarts_the_delay_between_starts() {
    let settings = Overload::default();
    let sample = sample(20 * GIB);
    let waited = |age| {
        let count = Agents::count([Activity::Starting(age), Activity::Pooled]);
        agent_room(&sample, count, &settings).fits()
    };
    assert_eq!(waited(Duration::ZERO), Err(None));
    assert_eq!(waited(STAGGER - Duration::from_secs(1)), Err(None));
    assert_eq!(waited(STAGGER), Ok(()));
    assert_eq!(waited(STAGGER * 2), Ok(()));
}

#[test]
fn a_reserve_past_free_ram_counts_toward_the_budget_s_deficit() {
    let settings = Overload::default();
    let short = HostSample {
        reserve_short: 5 * GIB,
        ..sample(0)
    };
    let budget = budget(&short, Agents::default(), &settings);
    assert_eq!(
        budget.map(|budget| (budget.free, budget.deficit)),
        Some((0, 5 * GIB))
    );
}

#[test]
fn the_reserve_s_shortfall_is_what_its_outside_margin_passes_in_ram() {
    let settings = Overload::default();
    let reading = load::MemoryReading {
        memory: load::Memory {
            total: 100 * GIB,
            available: 40 * GIB,
        },
        swap: None,
        stall: None,
        swap_ins: None,
        flow: None,
        work: Some(load::WorkMemory::Read {
            memory: load::Memory {
                total: 50 * GIB,
                available: 20 * GIB,
            },
            in_use: Some(30 * GIB),
            stall: None,
            throttled: false,
            flow: None,
        }),
        pressure: load::MemoryPressure {
            critical: None,
            stalled: None,
            warning: false,
            safe: true,
        },
        native: None,
    };
    let room = memory_room(reading.memory, &settings);
    let reserve = |outside| Reserve {
        lent: Lent::default(),
        outside,
        ..covered(GIB)
    };
    assert_eq!(reserve_short(&reading, &settings, reserve(room)), 0);
    assert_eq!(
        reserve_short(&reading, &settings, reserve(room + 4 * GIB)),
        3 * GIB
    );
    let unmeasured = load::MemoryReading {
        work: None,
        ..reading
    };
    assert_eq!(
        reserve_short(&unmeasured, &settings, reserve(room + 4 * GIB)),
        0,
        "without a reading of the work, memory outside Shoal keeps no margin"
    );
}

#[test]
fn a_running_build_without_an_estimate_reserves_its_count_less_what_it_holds() {
    let unknown = Activity::Measured {
        expected: None,
        margin: 0,
        using: GIB,
    };
    let agents = Agents::count([unknown]);
    assert_eq!(
        agents.command_reservation,
        agents.unestimated_build().saturating_sub(GIB)
    );
}

#[test]
fn a_granted_job_leaves_the_first_job_s_exception_to_itself() {
    let settings = Overload::default();
    let room = |activities: &[Activity]| {
        measured_room(
            &sample(GIB),
            Agents::count(activities.iter().copied()),
            &settings,
        )
    };
    assert_eq!(room(&[Activity::GrantedJob]), Room::Idle { beside: None });
    let beside_a_job = [Activity::GrantedJob, job(MINUTE, Some(GIB), Some(GIB))];
    assert!(
        matches!(room(&beside_a_job), Room::Free { .. }),
        "{:?}",
        room(&beside_a_job)
    );
}

/// A reserve whose `bytes` swap on disk holds.
fn covered(bytes: u64) -> Reserve {
    Reserve {
        lent: Lent::default(),
        covered: bytes,
        outside: 0,
    }
}

#[test]
fn an_idle_machine_starts_a_build_where_its_central_prediction_fits_beside_outside_memory() {
    let settings = Overload::default();
    let gib = |count: u64| count << 30;
    let pressure = load::MemoryPressure {
        critical: None,
        stalled: None,
        warning: false,
        safe: true,
    };
    let reading = |work| load::MemoryReading {
        memory: load::Memory {
            total: gib(100),
            available: gib(40),
        },
        swap: None,
        stall: None,
        swap_ins: None,
        flow: None,
        work,
        pressure,
        native: None,
    };
    let work = load::WorkMemory::Read {
        memory: load::Memory {
            total: gib(50),
            available: gib(20),
        },
        in_use: Some(gib(30)),
        stall: None,
        throttled: false,
        flow: None,
    };
    let warning = gib(100) * u64::from(settings.warning.memory_used_percent) / 100;
    let beside = outside_room(&reading(Some(work)), &settings, gib(5));
    assert_eq!(beside, Some(warning - gib(30) - gib(5)));
    assert_eq!(outside_room(&reading(None), &settings, gib(5)), None);

    let idle = HostSample {
        outside_room: beside,
        ..sample(0)
    };
    let room = measured_room(&idle, Agents::default(), &settings);
    assert_eq!(room, Room::Idle { beside });
    let left = beside.unwrap_or_default();
    let build = |whole, central| Some(Footprint { whole, central });
    assert_eq!(room.fits_beside_outside(build(left, left)), Ok(None));
    // Only its central prediction fits, so its margin gives way to
    // memory outside Shoal, which leaves it all that is left.
    assert_eq!(
        room.fits_beside_outside(build(left + gib(10), left)),
        Ok(Some(left))
    );
    assert_eq!(
        room.fits_beside_outside(build(left + gib(10), left + 1)),
        Err(Some(HeldBy::Memory {
            needed: left + 1,
            left,
            whole_machine: false,
        }))
    );
    assert_eq!(room.fits_beside_outside(None), Ok(None));
    let unknown = Room::Idle { beside: None };
    assert_eq!(
        unknown.fits_beside_outside(build(gib(100), gib(100))),
        Ok(None)
    );
}

/// Three builds each missing by their whole margin at once is far rarer
/// than one in ten, so their margins reserve the root of the sum of their
/// squares together. One build keeps its whole margin.
#[test]
fn running_builds_pool_what_their_margins_have_left() {
    let build = |margin| Activity::Measured {
        expected: Some(10 * GIB),
        margin,
        using: GIB,
    };
    let one = Agents::count([build(4 * GIB)]);
    assert_eq!(
        (one.command_reservation, one.margin_reserve),
        (5 * GIB, 4 * GIB)
    );

    let three = Agents::count([build(4 * GIB), build(4 * GIB), build(4 * GIB)]);
    assert_eq!(three.command_reservation, 15 * GIB);
    assert_eq!(three.margin_reserve, pooled_margin([4 * GIB; 3]));
    assert!(three.margin_reserve < 7 * GIB, "{}", three.margin_reserve);

    // A build past its central prediction has used part of its margin.
    let past = Activity::Measured {
        expected: Some(10 * GIB),
        margin: 4 * GIB,
        using: 8 * GIB,
    };
    let past = Agents::count([past]);
    assert_eq!(
        (past.command_reservation, past.margin_reserve),
        (0, 2 * GIB)
    );
}

#[test]
fn a_build_adds_only_what_its_margin_grows_the_pool_by() {
    assert_eq!(added_to_pool(0, 4 * GIB), 4 * GIB);
    assert_eq!(added_to_pool(3 * GIB, 4 * GIB), 2 * GIB);
    assert_eq!(added_to_pool(3 * GIB, 0), 0);
}

/// A command's and a CI job's margins pool together, as any two running
/// builds' do.
#[test]
fn commands_and_ci_jobs_pool_their_margins_together() {
    let command = Activity::Measured {
        expected: Some(10 * GIB),
        margin: 3 * GIB,
        using: GIB,
    };
    let estimate = shoal_protocol::runs::Estimate {
        memory: 12 * GIB,
        source: shoal_protocol::runs::EstimateSource::Own,
        margin: Some(shoal_protocol::runs::Margin {
            memory: 4 * GIB,
            errors: shoal_protocol::runs::EstimateSource::Own,
        }),
        duration: None,
    };
    let job = Activity::Job {
        age: MINUTE,
        cost: JobCost {
            estimate: Some(estimate),
            ..JobCost::default()
        },
        memory: Some(2 * GIB),
        outlasting: Some(0),
    };

    let agents = Agents::count([command, job]);

    assert_eq!(agents.command_reservation, 6 * GIB);
    assert_eq!(agents.job_reservation, 6 * GIB);
    assert_eq!(agents.margin_reserve, 5 * GIB);
}

#[test]
fn swap_s_covered_bytes_join_the_room_before_the_outside_margin_takes_its_share() {
    let reserve = Reserve {
        lent: Lent::default(),
        covered: 4 * GIB,
        outside: 5 * GIB,
    };

    assert_eq!(reserve.room_left(2 * GIB), GIB);
    assert_eq!(reserve.short_of(0), GIB);
}

#[test]
fn lent_bytes_raise_the_room_only_where_the_machine_s_ram_binds() {
    let settings = Overload::default();
    let gib = |count: u64| count << 30;
    let memory = |available| load::Memory {
        total: gib(20),
        available: gib(available),
    };
    let reading = |work: Option<u64>| load::MemoryReading {
        memory: memory(10),
        swap: None,
        stall: None,
        swap_ins: None,
        flow: None,
        work: work.map(|available| load::WorkMemory::Read {
            memory: memory(available),
            in_use: None,
            stall: None,
            throttled: false,
            flow: None,
        }),
        pressure: load::MemoryPressure {
            critical: None,
            stalled: None,
            warning: false,
            safe: true,
        },
        native: None,
    };
    let reserve = Reserve {
        lent: Lent {
            bytes: gib(5),
            to_new_builds: true,
        },
        ..Reserve::default()
    };
    let lent = |work| lent_room(&reading(work), &settings, reserve).bytes;

    assert_eq!(lent(None), gib(5));
    assert_eq!(lent(Some(12)), gib(2), "the work's limit leaves 2 GiB more");
    assert_eq!(lent(Some(4)), 0, "the work's limit binds already");
}

#[test]
fn lent_bytes_go_to_new_builds_on_idle_cores_and_leave_no_deficit() {
    let settings = Overload::default();
    let lent = |to_new_builds| HostSample {
        lent: Lent {
            bytes: 5 * GIB,
            to_new_builds,
        },
        ..sample(14 * GIB)
    };
    let beside = |estimate| Agents::count([job(MINUTE, Some(estimate * GIB), Some(GIB))]);
    let free = |room: Room| match room {
        Room::Free {
            memory, deficit, ..
        } => (memory / GIB, deficit / GIB),
        room => panic!("{room:?}"),
    };

    let build = |sample, estimate| free(measured_room(&sample, beside(estimate), &settings));
    assert_eq!(build(lent(true), 4), (11, 0));
    assert_eq!(build(lent(false), 4), (6, 0));
    assert_eq!(
        build(lent(false), 12),
        (0, 0),
        "the running build keeps them"
    );
    assert_eq!(build(lent(false), 16), (0, 1));
}
