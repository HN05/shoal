use super::Balanced;
use crate::placement::Placer;
use shoal_protocol::placement::{
    Reason, Skipped, SkippedBy,
    snapshot::{
        AgentStart, CallerOnly, Capacity, DEMAND_WINDOW, Demand, Exclusive, Launches, Lifetime,
        Machine, Mode, Registered, Request, SeedDelay, Snapshot, Weight,
    },
};

const ORIGIN: &str = "example.com/owner/repo";

/// A start of claude in the repository, in the mode `heavy` or `light`.
fn request(heavy: bool) -> Request {
    let mode = if heavy { "heavy" } else { "light" };
    Request {
        origin: Some(ORIGIN.into()),
        base: None,
        agent: Some(AgentStart {
            agent: Some("claude".into()),
            mode: Some(mode.into()),
            ..AgentStart::default()
        }),
        lifetime: Lifetime::Lasting,
        caller: "laptop".into(),
        parent: None,
        skipped: Vec::new(),
        origin_elsewhere: false,
        caller_only: Vec::new(),
    }
}

/// A machine that launches claude in the repository and outside one, of
/// `capacity`.
fn machine(id: &str, always_on: bool, capacity: Capacity) -> Machine {
    Machine {
        id: id.into(),
        name: id.into(),
        always_on,
        capacity: Some(Capacity {
            repositories: vec![registered(&["claude"])],
            launches: launches(&["claude"]),
            ..capacity
        }),
        speed: None,
        exclusive: Exclusive::default(),
    }
}

fn registered(agents: &[&str]) -> Registered {
    Registered {
        origin: ORIGIN.into(),
        launches: launches(agents),
        ..Registered::default()
    }
}

/// Settings that launch `agents`, with the modes `heavy` and `light` in a
/// repository, and `chat`, a light one without.
fn launches(agents: &[&str]) -> Launches {
    let mode = |name: &str, worktree, repository, weight| Mode {
        name: name.into(),
        worktree,
        branch: true,
        repository,
        label: None,
        weight,
    };
    Launches {
        agents: agents.iter().map(|agent| (*agent).into()).collect(),
        default_agent: None,
        modes: vec![
            mode("heavy", true, true, Weight::Heavy),
            mode("light", false, true, Weight::Light),
            mode("chat", false, false, Weight::Light),
        ],
    }
}

fn capacity(heavy_free: u32, memory_free: u64, heavy_waiting: u32) -> Capacity {
    Capacity {
        heavy_free,
        memory_free: Some(memory_free),
        heavy_waiting,
        light_free: true,
        ..Capacity::default()
    }
}

/// The machines `request` goes to among `machines`, first first, with why.
fn ranked(request: Request, machines: Vec<Machine>) -> Vec<(String, Reason)> {
    let placement = Balanced.place(&Snapshot { request, machines });
    (placement.ranked.into_iter())
        .map(|placed| (placed.machine.to_string(), placed.reason))
        .collect()
}

fn disposable(heavy: bool) -> Request {
    Request {
        lifetime: Lifetime::Disposable,
        ..request(heavy)
    }
}

fn laptop() -> Machine {
    machine("laptop", false, capacity(1, 8, 0))
}

/// A machine whose admission starts nothing now.
fn held(id: &str, always_on: bool) -> Machine {
    let held = Capacity {
        light_free: false,
        ..capacity(0, 0, 0)
    };
    machine(id, always_on, held)
}

#[test]
fn a_heavy_start_goes_to_the_always_on_machine_with_most_memory_and_a_free_slot() {
    let machines = vec![
        laptop(),
        machine("full", true, capacity(0, 64, 0)),
        machine("small", true, capacity(1, 4, 0)),
        machine("large", true, capacity(2, 32, 0)),
    ];
    let order: Vec<String> = (ranked(request(true), machines).into_iter())
        .map(|(machine, _)| machine)
        .collect();
    // A machine without room is never one to go to.
    assert_eq!(order, ["large", "small", "laptop"]);
}

#[test]
fn a_light_start_goes_first_to_a_machine_that_runs_no_heavy_agents() {
    let no_heavy = Capacity {
        max_heavy_agents: Some(0),
        ..capacity(0, 1, 0)
    };
    let machines = vec![
        laptop(),
        machine("waiting", true, capacity(0, 64, 3)),
        machine("idle", true, capacity(1, 32, 0)),
        machine("light", true, no_heavy),
    ];
    let ranked = ranked(request(false), machines);
    let order: Vec<&str> = ranked.iter().map(|(machine, _)| machine.as_str()).collect();
    assert_eq!(order, ["light", "idle", "waiting", "laptop"]);
    assert_eq!(ranked[2].1, Reason::HeavyWaiting { waiting: 3 });
}

/// The caller `fedora`, fast at the repository; `devmini`, slow at it; and
/// `shoal`, which runs no heavy agents and has no speed there.
fn without_heavy_agents_beside_a_slower_one() -> (Request, Vec<Machine>) {
    let request = Request {
        caller: "fedora".into(),
        ..request(false)
    };
    let no_heavy = Capacity {
        max_heavy_agents: Some(0),
        ..capacity(0, 8, 0)
    };
    let machines = vec![
        Machine {
            speed: Some(162),
            ..machine("fedora", true, capacity(2, 64, 0))
        },
        Machine {
            speed: Some(50),
            ..machine("devmini", true, capacity(1, 16, 0))
        },
        machine("shoal", true, no_heavy),
    ];
    (request, machines)
}

#[test]
fn a_light_start_prefers_a_machine_without_heavy_agents_over_a_slower_one_and_the_callers() {
    let (request, machines) = without_heavy_agents_beside_a_slower_one();
    let ranked = ranked(request, machines.clone());
    assert_eq!(ranked[0], ("shoal".into(), Reason::NoHeavyAgents));
    let order: Vec<&str> = ranked.iter().map(|(machine, _)| machine.as_str()).collect();
    assert_eq!(order, ["shoal", "fedora", "devmini"]);
    // A heavy start keeps going to the fastest machine with a slot.
    let heavy = Request {
        caller: "fedora".into(),
        ..self::request(true)
    };
    assert_eq!(self::order(heavy, machines), ["fedora", "devmini"]);
}

#[test]
fn a_light_start_stays_on_the_callers_machine_for_a_parents_worktree_or_a_forked_session() {
    let (request, machines) = without_heavy_agents_beside_a_slower_one();
    for uses in [CallerOnly::Worktree, CallerOnly::Fork] {
        let request = Request {
            caller_only: vec![uses],
            ..request.clone()
        };
        assert_eq!(
            ranked(request, machines.clone())[0],
            ("fedora".into(), Reason::CallerHasRoom),
            "a light start that uses its caller's {uses}"
        );
    }
}

/// An `always_on` machine with room for a heavy agent, at `speed`.
fn at_speed(id: &str, speed: Option<u32>) -> Machine {
    Machine {
        speed,
        ..machine(id, true, capacity(1, 32, 0))
    }
}

#[test]
fn a_heavy_start_goes_to_the_fastest_machine_and_a_light_one_to_the_slowest_with_as_much_room() {
    let machines = vec![
        laptop(),
        at_speed("unknown", None),
        at_speed("fast", Some(200)),
        at_speed("slow", Some(50)),
        // Less than a step faster than average, which leaves the order to
        // its room.
        Machine {
            speed: Some(120),
            ..machine("roomy", true, capacity(1, 64, 0))
        },
    ];
    let heavy = ranked(request(true), machines.clone());
    let order: Vec<&str> = heavy.iter().map(|(machine, _)| machine.as_str()).collect();
    // A machine without a speed ranks as an average one, not a slow one.
    assert_eq!(order, ["fast", "roomy", "unknown", "slow", "laptop"]);
    assert_eq!(heavy[0].1, Reason::Faster { speed: 200 });
    // A light start ranks by its room before speed.
    let light = ranked(request(false), machines);
    let order: Vec<&str> = light.iter().map(|(machine, _)| machine.as_str()).collect();
    assert_eq!(order, ["roomy", "slow", "unknown", "fast", "laptop"]);
}

#[test]
fn a_heavy_start_goes_to_a_slower_machine_that_starts_it_now_over_a_faster_one_where_it_waits() {
    let machines = vec![
        laptop(),
        Machine {
            speed: Some(200),
            ..machine("fast", true, capacity(1, 64, 1))
        },
        Machine {
            speed: Some(50),
            ..machine("slow", true, capacity(1, 8, 0))
        },
    ];
    let ranked = ranked(request(true), machines);
    let order: Vec<&str> = ranked.iter().map(|(machine, _)| machine.as_str()).collect();
    assert_eq!(order, ["slow", "fast", "laptop"]);
    assert_eq!(
        ranked[0].1,
        Reason::HeavySlot {
            memory_free: Some(8)
        }
    );
}

#[test]
fn lasting_work_leaves_a_caller_whose_memory_is_unhealthy_for_a_machine_with_room() {
    let mut request = request(true);
    request.caller = "workstation".into();
    // A machine whose memory reads unhealthy reports no room, whatever its
    // speed.
    let workstation = Machine {
        speed: Some(300),
        ..held("workstation", true)
    };
    let machines = vec![workstation, machine("server", true, capacity(1, 8, 0))];
    let order = |heavy| -> Vec<String> {
        let request = Request {
            agent: self::request(heavy).agent,
            ..request.clone()
        };
        (ranked(request, machines.clone()).into_iter())
            .map(|(machine, _)| machine)
            .collect()
    };
    assert_eq!(order(true), ["server", "workstation"]);
    assert_eq!(order(false), ["server", "workstation"]);
}

#[test]
fn a_speed_less_than_a_step_from_average_leaves_the_order_to_room() {
    let speed = |id: &str, speed, memory| Machine {
        speed: Some(speed),
        ..machine(id, true, capacity(1, memory, 0))
    };
    let order = |heavy, machines| -> Vec<String> {
        (ranked(request(heavy), machines).into_iter())
            .map(|(machine, _)| machine)
            .collect()
    };
    let heavy = vec![speed("quicker", 120, 8), speed("average", 100, 64)];
    assert_eq!(order(true, heavy), ["average", "quicker"]);
    let light = vec![speed("slower", 81, 8), speed("average", 100, 64)];
    assert_eq!(order(false, light), ["average", "slower"]);
    // A step past average leads whatever the room.
    let heavy = vec![speed("quicker", 130, 8), speed("average", 100, 64)];
    assert_eq!(order(true, heavy), ["quicker", "average"]);
}

#[test]
fn a_lasting_start_stays_on_the_callers_machine_without_a_machine_that_starts_it_now() {
    // An intermittent machine where heavy work waits, and a light agent
    // would wait too.
    let waiting = Capacity {
        light_free: false,
        ..capacity(1, 64, 1)
    };
    let machines = vec![
        machine("desk", false, waiting),
        held("laptop", false),
        held("server", true),
    ];
    let caller = Reason::Caller {
        lifetime: Lifetime::Lasting,
    };
    let all = |heavy| ranked(request(heavy), machines.clone());
    assert_eq!(all(true), [("laptop".into(), caller)]);
    assert_eq!(all(false), [("laptop".into(), caller)]);
    // A caller skipped for its agent tool, which the hub may not know of,
    // leaves no machine to go to rather than one without room.
    let mut machines = machines.clone();
    (machines[1].capacity.as_mut().into_iter()).for_each(|capacity| {
        capacity.repositories = vec![registered(&[])];
        capacity.launches.agents.clear();
    });
    assert_eq!(ranked(request(true), machines), []);
}

#[test]
fn a_lasting_start_overflows_to_an_intermittent_machine_while_every_always_on_one_makes_it_wait() {
    let mut request = request(true);
    request.caller = "server".into();
    let machines = vec![
        machine("server", true, capacity(1, 64, 2)),
        held("mini", true),
        machine("desk", false, capacity(1, 8, 0)),
    ];
    let ranked = ranked(request.clone(), machines.clone());
    let order: Vec<&str> = ranked.iter().map(|(machine, _)| machine.as_str()).collect();
    // The intermittent machine goes ahead even of the caller, where the
    // start would wait.
    assert_eq!(order, ["desk", "server"]);
    assert_eq!(ranked[0].1, Reason::Overflow);
    // A light start overflows only past every always_on machine that holds
    // light agents back.
    let light = Request {
        agent: self::request(false).agent,
        ..request
    };
    assert_eq!(self::ranked(light.clone(), machines.clone())[0].0, "server");
    let mut held_back = machines;
    held_back[0] = held("server", true);
    let ranked = self::ranked(light, held_back);
    assert_eq!(ranked[0], ("desk".into(), Reason::Overflow));
}

#[test]
fn an_always_on_machine_that_starts_lasting_work_now_keeps_it_from_intermittent_ones() {
    let machines = vec![
        laptop(),
        machine("desk", false, capacity(4, 64, 0)),
        machine("server", true, capacity(1, 64, 2)),
        machine("mini", true, capacity(1, 4, 0)),
    ];
    let order = order(request(true), machines);
    assert_eq!(order, ["mini", "server", "laptop"]);
}

#[test]
fn overflow_prefers_the_faster_intermittent_machine_and_the_callers_for_what_only_it_has() {
    let fast = Machine {
        speed: Some(200),
        ..machine("desk", false, capacity(1, 8, 0))
    };
    let machines = vec![
        held("server", true),
        laptop(),
        machine("tablet", false, capacity(1, 64, 0)),
        fast,
    ];
    let ranked = self::ranked(request(true), machines.clone());
    let order: Vec<&str> = ranked.iter().map(|(machine, _)| machine.as_str()).collect();
    assert_eq!(order, ["desk", "tablet", "laptop"]);
    assert!(ranked.iter().all(|(_, reason)| *reason == Reason::Overflow));
    let forked = Request {
        caller_only: vec![CallerOnly::Fork],
        ..request(true)
    };
    assert_eq!(self::order(forked, machines), ["laptop", "desk", "tablet"]);
}

#[test]
fn lasting_work_skips_an_always_on_machine_at_risk() {
    let mut at_risk = machine("server", true, capacity(4, 64, 0));
    (at_risk.capacity.as_mut().into_iter()).for_each(|capacity| capacity.at_risk = true);
    let machines = vec![at_risk, machine("desk", true, capacity(1, 8, 0)), laptop()];
    assert_eq!(ranked(request(true), machines.clone())[0].0, "desk");
    // Disposable work may still go there.
    let disposable = ranked(disposable(true), machines);
    assert!(disposable.iter().any(|(machine, _)| machine == "server"));
    // Nor does lasting work overflow to an intermittent machine at risk.
    let mut desk = machine("desk", false, capacity(1, 8, 0));
    (desk.capacity.as_mut().into_iter()).for_each(|capacity| capacity.at_risk = true);
    let overflowing = ranked(request(true), vec![held("server", true), desk]);
    assert!(overflowing.iter().all(|(machine, _)| machine != "desk"));
}

#[test]
fn an_always_on_caller_with_room_keeps_only_a_start_that_uses_what_only_it_has() {
    let mut request = request(true);
    request.caller = "home".into();
    let machines = vec![
        machine("home", true, capacity(1, 4, 0)),
        machine("large", true, capacity(1, 64, 0)),
    ];
    assert_eq!(
        self::order(request.clone(), machines.clone()),
        ["large", "home"]
    );
    for uses in CallerOnly::ALL {
        let request = Request {
            caller_only: vec![*uses],
            ..request.clone()
        };
        assert_eq!(
            ranked(request, machines.clone())[0],
            ("home".into(), Reason::CallerHasRoom),
            "a start that uses its caller's {uses}"
        );
    }
}

#[test]
fn a_disposable_start_goes_to_an_intermittent_machine_with_room_before_an_always_on_one() {
    let machines = vec![
        held("laptop", false),
        machine("server", true, capacity(4, 64, 0)),
        machine("desk", false, capacity(1, 8, 0)),
        held("tablet", false),
    ];
    let ranked = ranked(disposable(true), machines);
    let order: Vec<&str> = ranked.iter().map(|(machine, _)| machine.as_str()).collect();
    assert_eq!(order, ["desk", "server", "laptop"]);
    assert_eq!(ranked[0].1, Reason::Intermittent);
    assert_eq!(
        ranked[1].1,
        Reason::HeavySlot {
            memory_free: Some(64)
        }
    );
}

#[test]
fn a_disposable_start_leaves_an_always_on_caller_for_an_intermittent_machine() {
    let mut request = disposable(false);
    request.caller = "home".into();
    let machines = vec![
        machine("home", true, capacity(1, 64, 0)),
        machine("desk", false, capacity(1, 8, 0)),
    ];
    let order: Vec<String> = (ranked(request, machines).into_iter())
        .map(|(machine, _)| machine)
        .collect();
    assert_eq!(order, ["desk", "home"]);
}

#[test]
fn a_disposable_start_stays_on_an_intermittent_caller_with_room_for_what_only_it_has() {
    let machines = vec![
        machine("desk", false, capacity(4, 64, 0)),
        laptop(),
        machine("server", true, capacity(4, 64, 0)),
    ];
    let copy = Request {
        caller_only: vec![CallerOnly::Worktree],
        ..disposable(true)
    };
    assert_eq!(
        self::order(copy, machines.clone()),
        ["laptop", "desk", "server"]
    );
    assert_eq!(
        self::order(disposable(true), machines),
        ["desk", "laptop", "server"]
    );
}

#[test]
fn a_disposable_start_stays_on_the_callers_machine_without_a_machine_with_room() {
    let machines = vec![held("desk", false), held("server", true)];
    let mut request = disposable(true);
    request.caller = "desk".into();
    let caller = Reason::Caller {
        lifetime: Lifetime::Disposable,
    };
    assert_eq!(ranked(request, machines), [("desk".into(), caller)]);
}

#[test]
fn a_start_skips_machines_without_its_repository_or_agent_tool() {
    let mut elsewhere = machine("elsewhere", true, capacity(1, 64, 0));
    (elsewhere.capacity.as_mut().into_iter()).for_each(|capacity| capacity.repositories.clear());
    let mut codex = machine("codex", true, capacity(1, 64, 0));
    (codex.capacity.as_mut().into_iter()).for_each(|capacity| {
        capacity.repositories = vec![registered(&["codex"])];
        capacity.launches.agents = vec!["codex".into()];
    });
    let mut undescribed = machine("undescribed", true, capacity(1, 64, 0));
    undescribed.capacity = None;
    let machines = vec![laptop(), elsewhere, codex, undescribed];
    let placement = Balanced.place(&Snapshot {
        request: request(true),
        machines: machines.clone(),
    });
    let skipped = |machine: &str, why| Skipped {
        machine: machine.into(),
        why,
    };
    assert_eq!(
        placement.skipped,
        [
            skipped("elsewhere", SkippedBy::NoRepository),
            skipped("codex", SkippedBy::NoAgent),
            skipped("undescribed", SkippedBy::Undescribed),
        ]
    );
    // The caller's machine has the repository the start found there.
    let mut caller = laptop();
    (caller.capacity.as_mut().into_iter()).for_each(|capacity| capacity.repositories.clear());
    let snapshot = Snapshot {
        request: request(true),
        machines: vec![caller],
    };
    let chosen = Balanced.place(&snapshot).chosen().cloned();
    assert_eq!(
        chosen.map(|placed| placed.machine.to_string()),
        Some("laptop".into())
    );
    // A chat without a repository needs none.
    let mut chat = request(true);
    chat.origin = None;
    (chat.agent.iter_mut()).for_each(|start| start.mode = Some("chat".into()));
    assert_eq!(ranked(chat, machines)[0].0, "elsewhere");
}

#[test]
fn a_machine_launches_the_agents_of_each_repository_by_its_settings() {
    let mut server = machine("server", true, capacity(1, 64, 0));
    (server.capacity.as_mut().into_iter())
        .for_each(|capacity| capacity.repositories = vec![registered(&["claude", "reviewer"])]);
    let mut start = request(true);
    (start.agent.iter_mut()).for_each(|start| start.agent = Some("reviewer".into()));
    let machines = vec![laptop(), server];
    assert_eq!(ranked(start.clone(), machines.clone())[0].0, "server");
    // Outside the repository, its config defines no such agent.
    start.origin = None;
    (start.agent.iter_mut()).for_each(|start| start.mode = Some("chat".into()));
    let placement = Balanced.place(&Snapshot {
        request: start,
        machines,
    });
    let skipped: Vec<_> = (placement.skipped.iter())
        .map(|skipped| (skipped.machine.to_string(), skipped.why))
        .collect();
    let no_agent = |id: &str| (id.to_owned(), SkippedBy::NoAgent);
    assert_eq!(skipped, [no_agent("laptop"), no_agent("server")]);
}

#[test]
fn a_start_skips_machines_whose_user_walked_away() {
    let away = |id: &str| {
        let mut machine = machine(id, true, capacity(1, 64, 0));
        (machine.capacity.as_mut().into_iter()).for_each(|capacity| capacity.away = true);
        machine
    };
    let mut caller = away("laptop");
    caller.always_on = false;
    let machines = vec![
        caller,
        away("desktop"),
        machine("server", true, capacity(1, 8, 0)),
    ];
    let placement = Balanced.place(&Snapshot {
        request: request(true),
        machines,
    });
    let skipped: Vec<_> = (placement.skipped.iter())
        .map(|skipped| (skipped.machine.to_string(), skipped.why))
        .collect();
    let away = |id: &str| (id.to_owned(), SkippedBy::Away);
    assert_eq!(skipped, [away("laptop"), away("desktop")]);
    assert_eq!(placement.chosen().unwrap().machine.to_string(), "server");
}

#[test]
fn a_start_skips_a_paused_machine_even_while_its_user_is_away() {
    let mut paused = machine("desktop", true, capacity(4, 64, 0));
    (paused.capacity.as_mut().into_iter()).for_each(|capacity| {
        capacity.paused = Some(shoal_time::UnixTime::from_seconds(10));
        capacity.away = true;
    });
    let machines = vec![laptop(), paused];
    let placement = Balanced.place(&Snapshot {
        request: request(true),
        machines,
    });
    let skipped: Vec<_> = (placement.skipped.iter())
        .map(|skipped| (skipped.machine.to_string(), skipped.why))
        .collect();
    assert_eq!(skipped, [("desktop".to_owned(), SkippedBy::Paused)]);
    assert_eq!(placement.chosen().unwrap().machine.to_string(), "laptop");
}

/// `machine`, which alone serves another repository, of `demand`.
fn serving_alone(machine: Machine, demand: Demand) -> Machine {
    Machine {
        exclusive: Exclusive {
            repositories: vec!["example.com/owner/app".into()],
            demand,
        },
        ..machine
    }
}

/// The demand of a repository that kept a machine busy for `percent` of
/// the demand window, with `heavy_waiting` heavy agents waiting.
fn demand(percent: u64, heavy_waiting: u32) -> Demand {
    Demand {
        busy_seconds: DEMAND_WINDOW.as_secs() * percent / 100,
        heavy_waiting,
    }
}

fn order(request: Request, machines: Vec<Machine>) -> Vec<String> {
    (ranked(request, machines).into_iter())
        .map(|(machine, _)| machine)
        .collect()
}

#[test]
fn work_of_another_repository_avoids_a_machine_whose_exclusive_work_waits() {
    let mac = serving_alone(machine("mac", true, capacity(1, 64, 1)), demand(0, 1));
    let linux = machine("linux", true, capacity(1, 8, 0));
    assert_eq!(
        order(request(true), vec![laptop(), mac.clone(), linux]),
        ["linux", "mac", "laptop"]
    );
    // While no other machine fits, the start still goes there.
    let laptop = || held("laptop", false);
    assert_eq!(
        order(
            request(true),
            vec![laptop(), mac.clone(), held("linux", true)]
        ),
        ["mac", "laptop"]
    );
    // Its own repository's work is no other repository's.
    let own = Request {
        origin: Some("example.com/owner/app".into()),
        ..request(true)
    };
    let mac = Machine {
        capacity: (mac.capacity).map(|capacity| Capacity {
            repositories: vec![Registered {
                origin: "example.com/owner/app".into(),
                ..registered(&["claude"])
            }],
            ..capacity
        }),
        ..mac
    };
    assert_eq!(order(own, vec![laptop(), mac]), ["mac", "laptop"]);
}

#[test]
fn a_machine_whose_exclusive_repositories_kept_it_busy_ranks_later() {
    let busy = serving_alone(machine("mac", true, capacity(1, 64, 0)), demand(30, 0));
    let linux = machine("linux", true, capacity(1, 8, 0));
    assert_eq!(
        order(request(true), vec![busy, linux.clone()]),
        ["linux", "mac"]
    );
    // A rarely used exclusive repository costs nothing.
    let rarely = serving_alone(machine("mac", true, capacity(1, 64, 0)), demand(5, 0));
    assert_eq!(order(request(true), vec![rarely, linux]), ["mac", "linux"]);
}

#[test]
fn a_ci_job_ranks_machines_without_agent_tools_by_where_it_has_room() {
    let mut job = disposable(true);
    job.agent = None;
    job.caller = "server".into();
    let launches_none = |mut machine: Machine| {
        for capacity in machine.capacity.iter_mut() {
            capacity.launches.agents.clear();
            let repositories = capacity.repositories.iter_mut();
            repositories.for_each(|registered| registered.launches.agents.clear());
        }
        machine
    };
    let machines = vec![
        launches_none(machine("server", true, capacity(1, 64, 0))),
        launches_none(machine("desk", false, capacity(1, 8, 0))),
        held("tablet", false),
    ];
    let placement = Balanced.place(&Snapshot {
        request: job,
        machines,
    });
    assert_eq!(placement.rank_of(&"desk".into()), 0);
    assert_eq!(placement.rank_of(&"server".into()), 1);
    // A machine without room ranks after all that have it.
    assert_eq!(placement.rank_of(&"tablet".into()), 2);
}

#[test]
fn a_start_takes_the_weight_of_the_mode_each_machine_resolves() {
    // Neither always_on machine has a heavy slot free.
    let review = |weight| {
        move |mut machine: Machine| {
            for capacity in machine.capacity.iter_mut() {
                let modes = &mut capacity.repositories[0].launches.modes;
                modes.push(Mode {
                    name: "review".into(),
                    worktree: false,
                    branch: true,
                    repository: true,
                    label: None,
                    weight,
                });
            }
            machine
        }
    };
    let machines = vec![
        laptop(),
        review(Weight::Heavy)(machine("heavy", true, capacity(0, 64, 0))),
        review(Weight::Light)(machine("light", true, capacity(0, 8, 0))),
    ];
    let mut start = request(true);
    (start.agent.iter_mut()).for_each(|start| start.mode = Some("review".into()));
    let placement = Balanced.place(&Snapshot {
        request: start,
        machines,
    });
    let ranked: Vec<String> = (placement.ranked.iter())
        .map(|placed| placed.machine.to_string())
        .collect();
    assert_eq!(ranked, ["light"]);
    let laptop = Skipped {
        machine: "laptop".into(),
        why: SkippedBy::NoMode,
    };
    assert_eq!(placement.skipped, [laptop]);
}

#[test]
fn a_start_outside_its_checkouts_repository_spares_the_machine_that_alone_serves_it() {
    let mac = Machine {
        exclusive: Exclusive {
            repositories: vec![ORIGIN.into()],
            demand: demand(0, 1),
        },
        ..machine("mac", true, capacity(1, 64, 0))
    };
    let linux = machine("linux", true, capacity(1, 8, 0));
    // Light work of the repository is the work mac alone serves.
    let machines = vec![mac, linux];
    assert_eq!(order(request(false), machines.clone()), ["mac", "linux"]);
    // A chat without a repository is work of another repository there.
    let mut chat = request(false);
    (chat.agent.iter_mut()).for_each(|start| start.mode = Some("chat".into()));
    assert_eq!(order(chat, machines), ["linux", "mac"]);
}

/// An `always_on` machine with room for a heavy agent and `memory_free`
/// spare, at `speed`, whose seed of the repository is `delay` seconds from
/// current, none where it cannot tell.
fn seeding(id: &str, (memory_free, speed): (u64, Option<u32>), delay: Option<u64>) -> Machine {
    let mut machine = Machine {
        speed,
        ..machine(id, true, capacity(1, memory_free, 0))
    };
    if let Some(capacity) = &mut machine.capacity {
        capacity.repositories[0].seed_delay = delay.map(delay_of);
    }
    machine
}

fn delay_of(seconds: u64) -> SeedDelay {
    SeedDelay::new(std::time::Duration::from_secs(seconds))
}

#[test]
fn work_from_the_seed_goes_where_the_seed_is_current_soonest_before_speed_and_memory() {
    let machines = vec![
        seeding("unknown", (64, Some(300)), None),
        seeding("behind", (64, Some(300)), Some(600)),
        seeding("building", (8, None), Some(90)),
        seeding("current", (4, None), Some(0)),
    ];
    let expected = ["current", "building", "behind", "unknown"];
    assert_eq!(order(request(true), machines.clone()), expected);
    let mut job = disposable(true);
    job.agent = None;
    assert_eq!(order(job, machines), expected);
}

#[test]
fn seed_delays_within_a_step_leave_the_order_to_speed_and_memory() {
    let machines = vec![
        seeding("current", (4, None), Some(0)),
        seeding("nearly", (64, None), Some(59)),
    ];
    assert_eq!(order(request(true), machines), ["nearly", "current"]);
}

#[test]
fn a_start_that_makes_no_worktree_or_copies_one_ranks_no_machine_by_its_seed() {
    let machines = vec![
        seeding("current", (4, None), Some(0)),
        seeding("unknown", (64, None), None),
    ];
    // The light mode starts without a worktree.
    let light = order(request(false), machines.clone());
    assert_eq!(light, ["unknown", "current"]);
    let copy = Request {
        caller_only: vec![CallerOnly::Worktree],
        ..request(true)
    };
    assert_eq!(order(copy, machines), ["unknown", "current"]);
}

#[test]
fn a_heavy_start_goes_where_it_starts_now_before_where_its_seed_is_current() {
    let waits = Machine {
        capacity: (seeding("waits", (64, None), Some(0)).capacity).map(|capacity| Capacity {
            heavy_waiting: 1,
            ..capacity
        }),
        ..seeding("waits", (64, None), Some(0))
    };
    let machines = vec![waits, seeding("behind", (8, None), Some(600))];
    assert_eq!(order(request(true), machines), ["behind", "waits"]);
}
