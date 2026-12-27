use super::*;
use crate::queue::replay::{Cpu, Load, Memory, Outside, RunCurve, RunOf};
use shoal_daemon_base::run_usage::RunKey;
use shoal_protocol::{priority::Priority, rank::Tier};

const GIB: u64 = 1 << 30;
const ORIGIN: &str = "remote:example.com/app";
const CORES: Cpu = Cpu {
    cores: 16,
    agent_millicores: 250,
};

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(1_000_000 + seconds)
}

fn minutes(minutes: u64) -> Duration {
    Duration::from_secs(minutes * 60)
}

/// A machine named `name` whose work may use `gib` GiB on [`CORES`], with
/// the repository `app` and its CI jobs, whose seed builds ran as
/// `seed_runs`.
fn machine(name: &str, gib: u64, seed_runs: Vec<SeedRun>) -> NetworkMachine {
    let repository = RepositoryId::from(format!("{name}-app"));
    NetworkMachine {
        name: name.to_owned(),
        always_on: true,
        recording: Recording {
            memory: Memory {
                work: gib * GIB,
                critical: gib * GIB,
                swap: None,
            },
            cpu: CORES,
            load: Load::default(),
            arrivals: Vec::new(),
            history: HashMap::new(),
            outside: Outside::default(),
            policy: crate::queue::replay::Policy::default(),
            reaction: crate::queue::replay::Reaction::default(),
        },
        repositories: HashMap::from([(ORIGIN.to_owned(), repository.clone())]),
        runs_jobs: HashSet::from([ORIGIN.to_owned()]),
        seed_runs: HashMap::from([(repository, seed_runs)]),
    }
}

/// A pooled task of `kind` arriving `seconds` in, which holds 4 GiB for
/// `runs_for` once it starts, `from_current_seed` for a CI job.
fn pooled(kind: WaitKind, seconds: i64, runs_for: Option<Duration>) -> PooledArrival {
    let job = kind == WaitKind::Job;
    PooledArrival {
        arrival: Arrival {
            id: format!("recorded/{kind:?} {seconds}").into(),
            kind,
            repository: None,
            space: Some(format!("pooled {seconds}").into()),
            priority: Priority::NORMAL,
            tier: Tier::New,
            at: at(seconds),
            light: false,
            run: job.then(|| RunOf {
                repository: "recorded-app".into(),
                key: RunKey::CiJob {
                    workflow: "ci.yml".into(),
                    name: "test".into(),
                    labels: vec!["shoal".into()].into(),
                },
                arguments: None,
            }),
            estimate: Some(4 * GIB),
            peak: 4 * GIB,
            curve: None,
            runs_for,
            started_at: at(seconds),
            pooled: true,
            follows: None,
            needs: Vec::new(),
            exclusive: Vec::new(),
        },
        origin: ORIGIN.to_owned(),
        from_current_seed: runs_for.filter(|_| job),
    }
}

/// Two machines, where the branch moved half an hour before the work: the
/// small one built its seed since, in 20 minutes, while the large one's seed
/// is behind and its next build would take as long.
fn warm_small_and_stale_large(pooled: Vec<PooledArrival>) -> Network {
    let small = machine("small", 16, vec![SeedRun::ended(at(-1700), at(-500))]);
    let large = machine("large", 64, vec![SeedRun::ended(at(-5000), at(-3800))]);
    Network {
        machines: vec![small, large],
        pooled,
        moves: HashMap::from([(ORIGIN.to_owned(), vec![at(-1800)])]),
    }
}

#[test]
fn the_seed_delay_stage_sends_a_job_to_the_warm_seed_which_it_finishes_sooner_from() {
    let job = pooled(WaitKind::Job, 0, Some(minutes(10)));
    let network = warm_small_and_stale_large(vec![job]);

    let comparison = compare(&network, Duration::from_secs(3600), Estimates::Recorded);

    let balanced = &comparison.policies[&Policy::Balanced];
    let blind = &comparison.policies[&Policy::WithoutSeedDelay];
    let text = comparison.render();
    assert_eq!(balanced.machines["small"].pooled, 1, "{text}");
    assert_eq!(blind.machines["large"].pooled, 1, "{text}");
    let ran = |report: &NetworkReport| report.jobs.runs.map(|runs| runs.max);
    assert_eq!(ran(balanced), Some(minutes(10).as_secs()), "{text}");
    assert_eq!(ran(blind), Some(minutes(30).as_secs()), "{text}");
    let behind = |report: &NetworkReport| report.jobs.seed_delays.map(|delays| delays.max);
    assert_eq!(behind(balanced), Some(0), "{text}");
    assert_eq!(behind(blind), Some(minutes(20).as_secs()), "{text}");
}

#[test]
fn a_pooled_job_keeps_its_curve_and_slows_on_the_granted_machine_s_cores() {
    let mut job = pooled(WaitKind::Job, 0, Some(minutes(10)));
    job.arrival.curve = Some(RunCurve::steady(4000));
    let mut network = warm_small_and_stale_large(vec![job]);
    network.machines[0].recording.cpu = Cpu { cores: 2, ..CORES };

    let comparison = compare(&network, Duration::from_secs(3600), Estimates::Recorded);

    let balanced = &comparison.policies[&Policy::Balanced];
    let blind = &comparison.policies[&Policy::WithoutSeedDelay];
    let text = comparison.render();
    assert_eq!(balanced.machines["small"].pooled, 1, "{text}");
    assert_eq!(blind.machines["large"].pooled, 1, "{text}");
    let ran = |report: &NetworkReport| report.jobs.runs.map(|runs| runs.max);
    assert_eq!(ran(balanced), Some(minutes(20).as_secs()), "{text}");
    assert_eq!(ran(blind), Some(minutes(30).as_secs()), "{text}");
}

#[test]
fn a_job_granted_a_current_seed_skips_the_rebuild_its_curve_starts_with() {
    let mut job = pooled(WaitKind::Job, 0, Some(minutes(30)));
    job.from_current_seed = Some(minutes(10));
    let rebuild = std::iter::repeat_n(8000, 20);
    let tests = std::iter::repeat_n(1000, 10);
    job.arrival.curve = Some(RunCurve::of_steps(
        minutes(1),
        rebuild.chain(tests).collect(),
    ));
    let mut network = warm_small_and_stale_large(vec![job]);
    network.machines[0].recording.cpu = Cpu { cores: 2, ..CORES };

    let report = replay(
        &network,
        Policy::Balanced,
        Duration::from_secs(3600),
        Estimates::Recorded,
    );

    assert_eq!(report.machines["small"].pooled, 1, "{report:?}");
    let ran = report.jobs.runs.map(|runs| runs.max);
    assert_eq!(ran, Some(minutes(10).as_secs()), "{report:?}");
}

#[test]
fn a_pooled_start_starts_on_one_machine_and_the_others_drop_their_claims() {
    let start = pooled(WaitKind::Launch, 0, Some(minutes(30)));
    let network = warm_small_and_stale_large(vec![start]);

    let report = replay(
        &network,
        Policy::Balanced,
        Duration::from_secs(3600),
        Estimates::Recorded,
    );

    let started: usize = report.machines.values().map(|machine| machine.pooled).sum();
    assert_eq!(started, 1, "{report:?}");
    let waits = report.starts.waits.expect("the start waited");
    assert!(waits.max <= STEP.as_secs() * 3, "{report:?}");
    assert_eq!(report.starts.unstarted, 0);
    let own_unstarted = report
        .machines
        .values()
        .map(|machine| machine.own.unstarted);
    assert_eq!(own_unstarted.sum::<usize>(), 0, "{report:?}");
}

#[test]
fn work_no_machine_takes_stays_in_the_pool_unstarted() {
    let mut job = pooled(WaitKind::Job, 0, Some(minutes(10)));
    job.origin = "remote:example.com/elsewhere".to_owned();
    let network = warm_small_and_stale_large(vec![job]);

    let report = replay(
        &network,
        Policy::Balanced,
        Duration::from_secs(600),
        Estimates::Recorded,
    );

    assert_eq!(report.jobs.unstarted, 1);
    assert_eq!(report.jobs.waits, None);
}

/// The cells of the first row of `table` named `name`.
fn row<'a>(table: &'a str, name: &str) -> Option<Vec<&'a str>> {
    let line = table.lines().find(|line| line.starts_with(name))?;
    let cells = line[name.len()..].split("  ").map(str::trim);
    Some(cells.filter(|cell| !cell.is_empty()).collect())
}

#[test]
fn a_comparison_renders_each_policy_s_pooled_work_side_by_side() {
    let job = pooled(WaitKind::Job, 0, Some(minutes(10)));
    let network = warm_small_and_stale_large(vec![job]);

    let text = compare(&network, Duration::from_secs(3600), Estimates::Recorded).render();

    let jobs = text
        .split_once("Pooled CI jobs")
        .map_or("", |(_, jobs)| jobs);
    let header = Some(vec!["balanced", "without seed delay"]);
    assert_eq!(row(&text, ""), header, "{text}");
    assert_eq!(row(&text, "Pooled CI jobs"), Some(vec!["1", "1"]), "{text}");
    let runs = vec!["10m00s / 10m00s / 10m00s", "30m00s / 30m00s / 30m00s"];
    assert_eq!(row(jobs, "  run"), Some(runs), "{text}");
    assert_eq!(
        row(&text, "Started on small"),
        Some(vec!["1", "0"]),
        "{text}"
    );
    assert!(text.contains("small's own work, balanced"), "{text}");
}

#[test]
fn a_job_that_never_runs_whole_counts_as_unfinished_and_in_no_run() {
    let job = pooled(WaitKind::Job, 0, Some(minutes(60)));
    let network = warm_small_and_stale_large(vec![job]);

    let report = replay(&network, Policy::Balanced, minutes(10), Estimates::Recorded);

    assert_eq!(report.jobs.unfinished, 1, "{report:?}");
    assert_eq!(report.jobs.runs, None, "{report:?}");
    assert!(report.jobs.waits.is_some(), "{report:?}");
}
