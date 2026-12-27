use super::*;
use crate::queue::replay::recording::Unwaited;
use crate::queue::replay::{Cpu, Recording};
use crate::queue::waits::{QueueWait, Started};
use shoal_daemon_base::run_usage::RunUsage;
use shoal_protocol::runs::CommandKey;

const GIB: u64 = 1 << 30;
const ORIGIN: &str = "app";
const CPU: Cpu = Cpu {
    cores: 8,
    agent_millicores: 250,
};

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(1_000_000 + seconds)
}

fn warming() -> RunKey {
    RunKey::SeedBuild {
        cache: "target".into(),
    }
}

fn ci_job() -> RunKey {
    RunKey::CiJob {
        workflow: "ci.yml".into(),
        name: "test".into(),
        labels: vec!["shoal".into()].into(),
    }
}

/// The wait of `kind` in `repository`, of the space `space`, queued at
/// `queued` and started at `start`, claimed from the pool where `pooled`
/// says.
fn started(
    kind: WaitKind,
    (repository, space): (&str, &str),
    (queued, start): (i64, i64),
    pooled: bool,
) -> Started {
    let run = match kind {
        WaitKind::Job => Some(ci_job()),
        WaitKind::SeedBuild => Some(warming()),
        _ => None,
    };
    Started {
        at: at(start),
        wait: QueueWait {
            entry: format!("{space} {start}").into(),
            kind,
            repository: Some(repository.into()),
            space: Some(space.into()),
            run,
            rank: None,
            light: false,
            memory: Some(2 * GIB),
            queued_at: at(queued),
            holds: Vec::new(),
            pooled,
        },
    }
}

/// A whole run of `key` in `repository` that started at `start` and ran
/// `seconds`.
fn run(repository: &str, key: RunKey, start: i64, seconds: u64) -> RecordedRun {
    RecordedRun {
        repository: repository.into(),
        key,
        usage: RunUsage {
            ended_at: at(start) + Duration::from_secs(seconds),
            peak_memory: 2 * GIB,
            duration: Duration::from_secs(seconds),
            whole: true,
            oom_killed: false,
            estimate: Some(2 * GIB),
            pauses: Vec::new(),
            stop: None,
            curve: Default::default(),
            after_stop: false,
            failed: false,
            shortfall: None,
            request: None,
            lesson: None,
            arguments: None,
        },
    }
}

/// The machine `name`, whose repository `<name>-app` has the origin
/// [`ORIGIN`], with what its store recorded.
fn machine(name: &str, recorded: Recorded) -> MachineRecorded {
    MachineRecorded {
        name: name.to_owned(),
        always_on: true,
        memory: Memory {
            work: 32 * GIB,
            critical: 32 * GIB,
            swap: None,
        },
        cpu: CPU,
        recorded,
        origins: HashMap::from([(format!("{name}-app").into(), ORIGIN.to_owned())]),
    }
}

/// A store of a machine that built its seed in ten minutes, took a seed
/// build of the branch's move twenty minutes before a CI job started, and
/// ran that job, a pooled start and a launch of its own.
fn ran_pooled_work() -> Recorded {
    Recorded {
        waits: vec![
            started(WaitKind::Job, ("ran-app", "job"), (0, 0), true),
            started(WaitKind::Launch, ("ran-app", "claimed"), (10, 20), true),
            started(WaitKind::Launch, ("ran-app", "own"), (30, 30), false),
        ],
        runs: vec![
            run("ran-app", warming(), -3000, 600),
            run("ran-app", ci_job(), 0, 1800),
        ],
        unwaited: Unwaited::default(),
        agent_ends: Vec::new(),
        origins: Vec::new(),
        seed_requests: vec![("ran-app".into(), at(-1200))],
    }
}

#[test]
fn pooled_work_leaves_its_machine_s_own_and_runs_from_a_current_seed_for_less() {
    let (network, _) = network(vec![machine("ran", ran_pooled_work())]);

    let own: Vec<_> = (network.machines[0].recording.arrivals.iter())
        .map(|arrival| arrival.id.to_string())
        .collect();
    assert_eq!(own, ["own 30 2"]);
    let pooled: Vec<_> = (network.pooled.iter())
        .map(|pooled| (pooled.arrival.id.to_string(), pooled.from_current_seed))
        .collect();
    assert_eq!(
        pooled,
        [
            ("ran/job 0 0".to_owned(), Some(Duration::from_secs(1200))),
            ("ran/claimed 20 1".to_owned(), None),
        ]
    );
}

#[test]
fn seed_requests_of_several_machines_within_the_spread_are_one_move() {
    let other = Recorded {
        seed_requests: vec![
            ("other-app".into(), at(-1140)),
            ("other-app".into(), at(600)),
        ],
        ..Recorded::default()
    };
    let machines = vec![machine("ran", ran_pooled_work()), machine("other", other)];

    let (network, _) = network(machines);

    assert_eq!(network.moves[ORIGIN], [at(-1200), at(600)]);
    let runs_jobs: Vec<_> = (network.machines.iter())
        .map(|machine| machine.runs_jobs.contains(ORIGIN))
        .collect();
    assert_eq!(runs_jobs, [true, false]);
}

#[test]
fn a_later_recording_knows_only_the_runs_before_the_network_s_first_wait() {
    let early = Recorded {
        waits: vec![started(
            WaitKind::Launch,
            ("early-app", "own"),
            (0, 0),
            false,
        )],
        ..Recorded::default()
    };
    let late = Recorded {
        waits: vec![started(
            WaitKind::Launch,
            ("late-app", "own"),
            (600, 600),
            false,
        )],
        runs: (1..=3)
            .map(|n| run("late-app", ci_job(), n * 100, 60))
            .collect(),
        ..Recorded::default()
    };

    let late = machine("late", late);
    let alone = recording::recording(late.recorded.clone(), late.memory, CPU).0;
    let (network, _) = network(vec![machine("early", early), late]);

    let repository = RepositoryId::from("late-app");
    let knows_the_job = |recording: &Recording| {
        let history = recording.history.get(&repository);
        history.is_some_and(|history| history.expected(&ci_job(), None).is_some())
    };
    assert!(knows_the_job(&alone), "{alone:?}");
    let late = &network.machines[1];
    assert!(!knows_the_job(&late.recording), "{late:?}");
}

#[test]
fn a_network_of_a_machine_that_kept_no_waits_replays_its_runs() {
    let command = RunKey::Command(CommandKey::Named("test".into()));
    let mut stand_in = started(
        WaitKind::Command,
        ("unwaited-app", "work"),
        (-500, -500),
        false,
    );
    stand_in.wait.run = Some(command.clone());
    let recorded = Recorded {
        unwaited: Unwaited {
            runs: vec![stand_in],
            ..Unwaited::default()
        },
        runs: vec![run("unwaited-app", command, -500, 60)],
        ..Recorded::default()
    };

    let (network, _) = network(vec![machine("unwaited", recorded)]);

    let arrivals: Vec<_> = (network.machines.iter())
        .flat_map(|machine| &machine.recording.arrivals)
        .map(|arrival| arrival.at)
        .collect();
    assert_eq!(arrivals, [at(-500)]);
}
