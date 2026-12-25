use crate::process::identity;
use crate::process::identity::Identity;
use crate::process::load::SampledWork;
use crate::process::usage;
use crate::process::usage::Reading;
use crate::workspace_usage::*;
use shoal_daemon_base::containers::ContainerUsage;
use shoal_protocol::space_names::SpaceSelector;
use std::collections::HashMap;
use std::collections::HashSet;
use std::time::Duration;
use tokio::time::Instant;

use shoal_ids::space_ids::SpaceId;

const SECOND: u64 = 1_000_000_000;

fn process(pid: u32, parent: u32, workspace: &str, cpu: u64) -> (Identity, (SpaceId, Reading)) {
    reaping(pid, parent, workspace, cpu, 0)
}

fn reaping(
    pid: u32,
    parent: u32,
    workspace: &str,
    cpu: u64,
    reaped: u64,
) -> (Identity, (SpaceId, Reading)) {
    (
        Identity {
            pid,
            birth: format!("birth-{pid}"),
            unique: None,
        },
        (
            workspace.into(),
            Reading {
                parent,
                cpu,
                reaped,
                memory: 1024,
                resident: 1024,
            },
        ),
    )
}

fn sample(
    time: Instant,
    processes: impl IntoIterator<Item = (Identity, (SpaceId, Reading))>,
) -> Sample {
    Sample {
        time,
        taken_at: shoal_protocol::time::UnixTime::from_seconds(1_700_000_000),
        programs: HashMap::new(),
        processes: processes.into_iter().collect(),
        unreaped: HashSet::new(),
        in_work_slice: HashSet::new(),
        oneshots: Oneshots::default(),
        commands: HashSet::new(),
    }
}

fn own_process() -> Identity {
    Identity {
        pid: std::process::id(),
        birth: "own".into(),
        unique: None,
    }
}
#[tokio::test(start_paused = true)]
async fn each_read_of_a_sample_tells_what_it_found_when_taken() {
    let mut taken = sample(
        Instant::now(),
        [
            process(10, 1, "a", SECOND),
            process(11, 10, "a", SECOND),
            process(12, 10, "a", SECOND),
            process(20, 1, "b", SECOND),
        ],
    );
    taken.unreaped.insert(Identity {
        pid: 12,
        birth: "birth-12".into(),
        unique: None,
    });
    taken.count_programs(|pids| {
        let mut programs = std::collections::BTreeMap::new();
        for pid in pids {
            *programs.entry(format!("p{}", pid / 10)).or_default() += 1;
        }
        programs
    });
    let taken_at = taken.taken_at;
    let mut usages = WorkspaceUsages::default();
    usages.record(Ok(taken), Ok(Vec::new()));
    let read = |after| {
        let now = Instant::now() + Duration::from_millis(after);
        let sampled = usages.sampled(&"a".into(), now);
        sampled.map(|sampled| (sampled.programs, sampled.taken_at))
    };
    let programs = [("p1".to_owned(), 2)].into();
    assert_eq!(read(900), Some((programs, taken_at)));
    assert_eq!(read(1_300), read(900));
}

#[tokio::test(start_paused = true)]
async fn cpu_counts_new_and_reaped_processes_once() {
    let start = Instant::now();
    let first = sample(
        start,
        [
            process(10, 1, "a", 5 * SECOND),
            process(11, 10, "a", 2 * SECOND),
            process(20, 1, "b", SECOND),
        ],
    );
    let alone = usage(None, &first, &mut HashMap::new());
    assert_eq!(alone["a"].processes, 2);
    assert_eq!(alone["a"].memory_bytes, 2048);
    assert_eq!(alone["a"].cpu_percent, None);
    // Over ten seconds, 11 used one more second before 10 reaped it,
    // 12 started and used two, and 10 used one itself.
    let second = sample(
        start + Duration::from_secs(10),
        [
            reaping(10, 1, "a", 6 * SECOND, 3 * SECOND),
            process(12, 10, "a", 2 * SECOND),
            process(20, 1, "b", SECOND),
        ],
    );
    let usage = usage(Some(&first), &second, &mut HashMap::new());
    assert_eq!(usage["a"].cpu_percent, Some(40.0));
    assert_eq!(usage["b"].cpu_percent, Some(0.0));
    assert_eq!(usage.len(), 2);
}

#[test]
fn a_space_s_commands_and_what_they_start_count_apart_from_its_agent() {
    // The agent 10 runs a shell 11, whose `shoal run` wrapper 12 runs the
    // command 13, which starts 14; 30 runs in another space under 13's PID
    // tree by a reused parent.
    let mut current = sample(
        Instant::now(),
        [
            process(10, 1, "a", 0),
            process(11, 10, "a", 0),
            process(12, 11, "a", 0),
            process(13, 12, "a", 0),
            process(14, 13, "a", 0),
            process(30, 13, "b", 0),
        ],
    );
    current.commands = HashSet::from([13]);
    let usage = usage(None, &current, &mut HashMap::new());
    assert_eq!(usage["a"].memory_bytes, 5 * 1024);
    assert_eq!(usage["a"].command_memory_bytes, 2 * 1024);
    assert_eq!(usage["a"].agent_memory_bytes(), 3 * 1024);
    assert_eq!(usage["b"].command_memory_bytes, 0);
}

#[tokio::test(start_paused = true)]
async fn descendants_reaped_through_ended_parents_count_once() {
    let start = Instant::now();
    let first = sample(
        start,
        [
            process(10, 1, "a", 0),
            process(11, 10, "a", SECOND),
            process(12, 11, "a", 2 * SECOND),
        ],
    );
    // 12 used one more second before 11 reaped it, and 10 then reaped 11,
    // which had used one more of its own.
    let second = sample(
        start + Duration::from_secs(10),
        [reaping(10, 1, "a", 0, 5 * SECOND)],
    );
    assert_eq!(
        usage(Some(&first), &second, &mut HashMap::new())["a"].cpu_percent,
        Some(20.0)
    );
}

#[tokio::test(start_paused = true)]
async fn exited_children_count_once_their_parent_reaps_them() {
    let start = Instant::now();
    let first = sample(
        start,
        [process(10, 1, "a", 0), process(11, 10, "a", 2 * SECOND)],
    );
    let mut second = sample(
        start + Duration::from_secs(10),
        [process(10, 1, "a", 0), process(11, 10, "a", 3 * SECOND)],
    );
    second.unreaped.insert(process(11, 10, "a", 0).0);
    let exited = usage(Some(&first), &second, &mut HashMap::new());
    assert_eq!(exited["a"].cpu_percent, Some(10.0));
    assert_eq!(exited["a"].processes, 1);
    assert_eq!(exited["a"].memory_bytes, 1024);
    let third = sample(
        start + Duration::from_secs(20),
        [reaping(10, 1, "a", 0, 3 * SECOND)],
    );
    assert_eq!(
        usage(Some(&second), &third, &mut HashMap::new())["a"].cpu_percent,
        Some(0.0)
    );
}

#[test]
fn processes_exiting_after_the_scan_are_followed_unreaped() {
    let own = own_process();
    let candidates = vec![(SpaceId::from("a"), own.clone())];
    let exited = read(candidates.clone(), Vec::new(), usage::read, |_| {
        Ok(State::Unreaped)
    })
    .unwrap();
    assert!(exited.processes.contains_key(&own));
    assert_eq!(exited.unreaped, HashSet::from([own.clone()]));
    let gone = read(candidates, Vec::new(), usage::read, |_| Ok(State::Gone)).unwrap();
    assert!(gone.processes.is_empty() && gone.unreaped.is_empty());
}

#[test]
fn processes_the_scan_misses_count_only_while_unreaped() {
    let own = own_process();
    let missed = || vec![(SpaceId::from("a"), own.clone())];
    let running = read(Vec::new(), missed(), usage::read, |_| Ok(State::Running)).unwrap();
    assert!(running.processes.is_empty());
    let exited = read(Vec::new(), missed(), usage::read, |_| Ok(State::Unreaped)).unwrap();
    assert_eq!(exited.unreaped, HashSet::from([own.clone()]));
}

#[test]
fn every_process_is_read_before_any_is_kept() {
    let child = process(11, 10, "a", 0);
    let parent = process(10, 1, "a", 0);
    let calls = std::cell::RefCell::new(Vec::new());
    let sample = read(
        vec![child.clone(), parent.clone()]
            .into_iter()
            .map(|(identity, (workspace, _))| (workspace, identity))
            .collect(),
        Vec::new(),
        |pid| {
            calls.borrow_mut().push(format!("read {pid}"));
            Ok(Some(child.1.1))
        },
        |identity| {
            calls.borrow_mut().push(format!("state {}", identity.pid));
            Ok(if identity.pid == 11 {
                State::Gone
            } else {
                State::Running
            })
        },
    )
    .unwrap();
    assert_eq!(
        *calls.borrow(),
        ["read 11", "read 10", "state 11", "state 10"]
    );
    assert_eq!(sample.processes.keys().collect::<Vec<_>>(), [&parent.0]);
}

#[tokio::test(start_paused = true)]
async fn time_a_reaper_shows_a_sample_late_counts_once() {
    let start = Instant::now();
    let mut pending = HashMap::new();
    let first = sample(
        start,
        [process(10, 1, "a", 0), process(11, 10, "a", 5 * SECOND)],
    );
    usage(None, &first, &mut pending);
    // 10 was read before it reaped 11, which used one more second and was
    // gone by its own read; 10 used one second itself.
    let second = sample(
        start + Duration::from_secs(10),
        [process(10, 1, "a", SECOND)],
    );
    assert_eq!(
        usage(Some(&first), &second, &mut pending)["a"].cpu_percent,
        Some(10.0)
    );
    assert_eq!(
        pending
            .values()
            .flatten()
            .map(|c| c.nanoseconds)
            .collect::<Vec<_>>(),
        [5 * SECOND]
    );
    // Now 10 shows 11's six seconds and one more of its own.
    let third = sample(
        start + Duration::from_secs(20),
        [reaping(10, 1, "a", 2 * SECOND, 6 * SECOND)],
    );
    assert_eq!(
        usage(Some(&second), &third, &mut pending)["a"].cpu_percent,
        Some(20.0)
    );
    assert!(pending.is_empty());
    let waiting = Counted {
        nanoseconds: SECOND,
        direct: true,
        carried: true,
    };
    let mut pending = HashMap::from([(process(10, 1, "a", 0).0, vec![waiting])]);
    usage(None, &third, &mut pending);
    assert!(pending.is_empty());
}

#[tokio::test(start_paused = true)]
async fn orphans_reaped_outside_the_workspace_are_not_subtracted_again() {
    let start = Instant::now();
    let mut pending = HashMap::new();
    let first = sample(
        start,
        [
            process(10, 1, "a", 0),
            process(11, 10, "a", SECOND),
            process(12, 11, "a", 5 * SECOND),
        ],
    );
    usage(None, &first, &mut pending);
    // 11 used one more second and exited, and 10 reaped it; its child 12
    // was orphaned to init, which reaped it.
    let second = sample(
        start + Duration::from_secs(10),
        [reaping(10, 1, "a", 0, 2 * SECOND)],
    );
    assert_eq!(
        usage(Some(&first), &second, &mut pending)["a"].cpu_percent,
        Some(10.0)
    );
    let third = sample(
        start + Duration::from_secs(20),
        [reaping(10, 1, "a", SECOND, 2 * SECOND)],
    );
    assert_eq!(
        usage(Some(&second), &third, &mut pending)["a"].cpu_percent,
        Some(10.0)
    );
    assert!(pending.is_empty());
}

#[tokio::test(start_paused = true)]
async fn time_awaited_by_an_ended_parent_passes_to_its_reaper() {
    let start = Instant::now();
    let mut pending = HashMap::new();
    let first = sample(
        start,
        [
            process(20, 1, "a", 0),
            process(10, 20, "a", 0),
            process(11, 10, "a", 5 * SECOND),
        ],
    );
    usage(None, &first, &mut pending);
    let second = sample(
        start + Duration::from_secs(10),
        [process(20, 1, "a", 0), process(10, 20, "a", 0)],
    );
    assert_eq!(
        usage(Some(&first), &second, &mut pending)["a"].cpu_percent,
        Some(0.0)
    );
    let third = sample(
        start + Duration::from_secs(20),
        [reaping(20, 1, "a", 0, 6 * SECOND)],
    );
    assert_eq!(
        usage(Some(&second), &third, &mut pending)["a"].cpu_percent,
        Some(10.0)
    );
    assert!(pending.is_empty());
}

#[test]
fn reaped_time_shows_direct_children_first_and_whole_descendants() {
    let counted = |nanoseconds, direct| Counted {
        nanoseconds,
        direct,
        carried: false,
    };
    let (shown, waiting) = reconcile(2, vec![counted(5, false), counted(1, true)]);
    assert_eq!(shown, 1);
    assert_eq!(
        waiting,
        [Counted {
            carried: true,
            ..counted(5, false)
        }]
    );
    let (shown, waiting) = reconcile(6, vec![counted(5, false), counted(1, true)]);
    assert_eq!((shown, waiting), (6, Vec::new()));
    let (shown, waiting) = reconcile(1, vec![counted(3, true)]);
    assert_eq!(shown, 1);
    assert_eq!(
        waiting,
        [Counted {
            carried: true,
            ..counted(2, true)
        }]
    );
    let (shown, waiting) = reconcile(0, waiting);
    assert_eq!((shown, waiting), (0, Vec::new()));
}

#[tokio::test(start_paused = true)]
async fn processes_reaped_elsewhere_lower_no_usage() {
    let start = Instant::now();
    let first = sample(start, [process(10, 1, "a", 5 * SECOND)]);
    let second = sample(start + Duration::from_secs(10), [process(30, 1, "a", 0)]);
    assert_eq!(
        usage(Some(&first), &second, &mut HashMap::new())["a"].cpu_percent,
        Some(0.0)
    );
}

#[tokio::test]
async fn readings_cover_the_processes_carrying_a_workspace_identity() {
    let id = SpaceId::generate();
    // The test binary's own helper, since platform binaries such as
    // macOS's sh hide their environment.
    let child = crate::stand_in::spawn_marked_child(
        crate::stand_in::marked_child().env(crate::env::SPACE, &id),
    );
    let processes = identity::Inventories::default()
        .scan_workspaces(HashSet::from([id.clone()]))
        .await
        .unwrap();
    let sample = read(processes, Vec::new(), usage::read, state).unwrap();
    assert!(sample.unreaped.is_empty());
    let [(identity, (workspace, reading))] = Vec::from_iter(sample.processes).try_into().unwrap();
    assert_eq!(Some(identity.pid), child.id());
    assert_eq!(workspace, id);
    assert_eq!(reading.parent, std::process::id());
    assert!(reading.memory > 0);
}

struct Held {
    readings: HashMap<u32, u64>,
    held: Option<u64>,
    learned: Option<u64>,
}

async fn hold(
    inventories: &identity::Inventories,
    usages: &mut WorkspaceUsages,
    id: &SpaceId,
) -> Held {
    let found = inventories
        .scan_workspaces(HashSet::from([id.clone()]))
        .await
        .unwrap();
    let sample = read(found, Vec::new(), usage::read, state).unwrap();
    let readings = (sample.processes.iter())
        .map(|(identity, (_, reading))| (identity.pid, reading.memory))
        .collect();
    let at = sample.time;
    usages.record(Ok(sample), Ok(Vec::new()));
    Held {
        readings,
        held: usages.get(id, at).map(|usage| usage.memory_bytes),
        learned: (usages.sampled(id, at)).map(|sampled| sampled.usage.memory_bytes),
    }
}

/// As a test starts its daemon, the workspace's process starts a child with a
/// cleared environment, which holds the workspace's memory.
#[tokio::test]
async fn a_workspace_holds_what_its_process_starts_with_a_cleared_environment() {
    use tokio::io::AsyncBufReadExt as _;
    let id = SpaceId::generate();
    let mut test = crate::stand_in::unmarked_child_parent()
        .env(crate::env::SPACE, &id)
        .spawn()
        .unwrap();
    let mut lines = tokio::io::BufReader::new(test.stdout.take().unwrap()).lines();
    let daemon = loop {
        let line = lines.next_line().await.unwrap();
        let line = line.expect("the test starts its daemon");
        if let Some(pid) = line.strip_prefix("unmarked child ") {
            break identity::capture(pid.parse().unwrap()).unwrap().unwrap();
        }
    };
    let daemon = crate::stand_in::Adopted { identity: daemon };
    let inventories = identity::Inventories::default();
    let mut usages = WorkspaceUsages::default();
    let both = hold(&inventories, &mut usages, &id).await;
    let pids = [test.id().unwrap(), daemon.identity.pid];
    assert_eq!(
        both.readings.keys().copied().collect::<HashSet<_>>(),
        HashSet::from(pids)
    );
    let sum = both.readings.values().sum::<u64>();
    assert!(both.readings.values().all(|memory| *memory > 0));
    assert_eq!((both.held, both.learned), (Some(sum), Some(sum)));
    if cfg!(target_os = "macos") {
        drop(test.stdin.take());
        test.wait().await.unwrap();
        let adopted = hold(&inventories, &mut usages, &id).await;
        let daemon_held = adopted.readings.get(&daemon.identity.pid).copied();
        assert_eq!(
            adopted.readings.keys().copied().collect::<Vec<_>>(),
            [daemon.identity.pid],
            "launchd adopted the daemon",
        );
        assert_eq!((adopted.held, adopted.learned), (daemon_held, daemon_held));
    }
}

#[tokio::test(start_paused = true)]
async fn failed_and_stalled_samples_report_nothing() {
    let start = Instant::now();
    let mut usages = WorkspaceUsages::default();
    usages.record(Ok(sample(start, [process(10, 1, "a", 0)])), Ok(Vec::new()));
    assert_eq!(usages.get(&SpaceId::from("a"), start).unwrap().processes, 1);
    assert_eq!(
        usages.get(&SpaceId::from("a"), start + STALE + SAMPLE_INTERVAL),
        None
    );
    let late = start + STALE + SAMPLE_INTERVAL;
    usages.record(
        Ok(sample(late, [process(10, 1, "a", SECOND)])),
        Ok(Vec::new()),
    );
    assert_eq!(
        usages.get(&SpaceId::from("a"), late).unwrap().cpu_percent,
        None
    );
    usages.record(Err(anyhow::anyhow!("unavailable")), Ok(Vec::new()));
    assert_eq!(usages.get(&SpaceId::from("a"), late), None);
}

#[tokio::test(start_paused = true)]
async fn containers_add_to_their_workspaces_usage_unless_unreadable() {
    let start = Instant::now();
    let containers = |cpu_percent| ContainerUsage {
        cpu_percent,
        memory_bytes: 4096,
        outlasting_bytes: 0,
    };
    let readings = || {
        Ok(vec![
            (SpaceId::from("a"), Ok(containers(25.0))),
            (SpaceId::from("b"), Ok(containers(5.0))),
            (SpaceId::from("c"), Err(anyhow::anyhow!("no runtime"))),
        ])
    };
    let processes = || [process(10, 1, "a", 0), process(30, 1, "c", 0)];
    let mut usages = WorkspaceUsages::default();
    usages.record(Ok(sample(start, processes())), readings());
    let usage = |id: &str, now| usages.get(&SpaceId::from(id), now).unwrap();
    assert_eq!(usage("a", start).memory_bytes, 1024 + 4096);
    assert_eq!(usage("a", start).cpu_percent, None);

    let later = start + SAMPLE_INTERVAL;
    usages.record(Ok(sample(later, processes())), readings());
    let usage = |id: &str| usages.get(&SpaceId::from(id), later).unwrap();
    assert_eq!(usage("a").cpu_percent, Some(25.0));
    assert_eq!(usage("a").processes, 1);
    assert_eq!(usage("b").cpu_percent, Some(5.0));
    assert_eq!(usage("b").memory_bytes, 4096);
    assert_eq!(usage("b").processes, 0);
    assert_eq!(usage("c").memory_bytes, 1024, "its processes alone");
    assert_eq!(usage("c").cpu_percent, None);

    let latest = later + SAMPLE_INTERVAL;
    let unread = Err(anyhow::anyhow!("no answer"));
    usages.record(Ok(sample(latest, processes())), unread);
    let usage = usages.get(&SpaceId::from("a"), latest).unwrap();
    assert_eq!(usage.memory_bytes, 1024 + 4096);
    assert_eq!(usage.cpu_percent, None);
}

#[tokio::test(start_paused = true)]
async fn work_outside_the_slice_is_told_apart_from_work_in_it() {
    let start = Instant::now();
    let in_slice = process(10, 1, "a", 0);
    let mut sampled = sample(start, [in_slice.clone(), process(20, 1, "b", 0)]);
    sampled.mark_work_slice(|pid| pid == in_slice.0.pid);
    let mut usages = WorkspaceUsages::default();
    usages.record(Ok(sampled), Ok(Vec::new()));
    assert_eq!(
        usages.memory(start),
        Some(SampledWork {
            all: 2048,
            outside_slice: 1024
        })
    );
    assert_eq!(usages.memory(start + STALE + SAMPLE_INTERVAL), None);
}

#[tokio::test(start_paused = true)]
async fn a_sample_missing_containers_gives_no_work_memory() {
    let start = Instant::now();
    let readings = |containers: ContainerReadings| {
        let mut usages = WorkspaceUsages::default();
        usages.record(Ok(sample(start, [process(10, 1, "a", 0)])), containers);
        usages.memory(start)
    };
    assert!(readings(Ok(Vec::new())).is_some());
    assert_eq!(readings(Err(anyhow::anyhow!("timed out"))), None);
    let failed = vec![("a".into(), Err(anyhow::anyhow!("no such project")))];
    assert_eq!(readings(Ok(failed)), None);
}

/// Four `spec (quint)` CI jobs on desktop on 24 December 2026, whose
/// containers `docker stats` showed holding 1.2 to 6.7 GiB, showed 0 GiB
/// held at once, each counted at its whole estimate, while their runtime
/// took longer than [`CONTAINER_READ_LIMIT`] to answer. The middle two
/// jobs' bytes are made up.
#[tokio::test(start_paused = true)]
async fn containers_that_drop_out_together_keep_what_they_hold_and_teach_nothing() {
    const GIB: u64 = 1 << 30;
    let jobs = ["q1", "q2", "q3", "q4"].map(SpaceId::from);
    let held = |gib: [f64; 4]| gib.map(|gib| (gib * GIB as f64) as u64);
    let read = |held: [u64; 4]| -> ContainerReadings {
        Ok((jobs.iter().zip(held))
            .map(|(job, memory_bytes)| {
                let usage = ContainerUsage {
                    cpu_percent: 100.0,
                    memory_bytes,
                    outlasting_bytes: 0,
                };
                (job.clone(), Ok(usage))
            })
            .collect())
    };
    let timed_out = || -> ContainerReadings {
        Err(anyhow::anyhow!(
            "the container runtime did not answer within 8 seconds"
        ))
    };
    let runners = || {
        let pids = (10..).zip(["q1", "q2", "q3", "q4"]);
        pids.map(|(pid, job)| process(pid, 1, job, 0))
    };
    let mut usages = WorkspaceUsages::default();
    let mut step = |at: Instant, containers: ContainerReadings| {
        let missed = usages.record(Ok(sample(at, runners())), containers);
        let held =
            (jobs.clone()).map(|job| usages.containers(&job, at).map(|held| held.memory_bytes));
        let learned = jobs.clone().map(|job| {
            let sampled = usages.sampled(&job, at);
            sampled.map(|sampled| sampled.usage.memory_bytes)
        });
        let rises = jobs.clone().map(|job| usages.rise_after_call(&job, at));
        let work = usages.memory(at).map(|work| work.all);
        (missed.is_some(), held, learned, rises, work)
    };
    let before = held([6.7, 4.0, 2.4, 1.2]);
    let start = Instant::now();
    step(start, read(before));

    let dropped = start + SAMPLE_INTERVAL;
    let (alerted, held_then, learned, rises, work) = step(dropped, timed_out());
    assert!(!alerted, "the latest reads still count");
    assert_eq!(held_then, before.map(Some));
    assert_eq!(learned, [None; 4], "a gap is not use");
    assert_eq!(rises, [None; 4]);
    assert_eq!(work, Some(before.iter().sum::<u64>() + 4 * 1024));

    let after = held([6.9, 4.2, 2.3, 1.3]);
    let recovered = dropped + SAMPLE_INTERVAL;
    let (alerted, held_then, learned, rises, _) = step(recovered, read(after));
    assert!(!alerted);
    assert_eq!(held_then, after.map(Some));
    assert_eq!(learned, after.map(|bytes| Some(bytes + 1024)));
    assert_eq!(rises, [None; 4], "the agents' memory did not rise");

    let (mut at, mut alerted) = (recovered, false);
    while at.duration_since(recovered) <= STALE {
        at += SAMPLE_INTERVAL;
        (alerted, ..) = step(at, timed_out());
    }
    let (_, held_then, learned, _, work) = step(at, timed_out());
    assert!(alerted, "a reading past stale leaves the work unread");
    assert_eq!(held_then, [None; 4]);
    assert_eq!(learned, [None; 4]);
    assert_eq!(work, None);
    let ranked = (jobs.clone()).map(|job| usages.get(&job, at).map(|usage| usage.memory_bytes));
    assert_eq!(
        ranked,
        [Some(1024); 4],
        "protection still ranks their processes"
    );
}

#[tokio::test(start_paused = true)]
async fn an_agent_s_rise_and_its_hourly_limit_outlast_unread_containers() {
    const GIB: u64 = 1 << 30;
    let space = SpaceId::from("a");
    let read = |memory_bytes| -> ContainerReadings {
        let usage = ContainerUsage {
            cpu_percent: 0.0,
            memory_bytes,
            outlasting_bytes: 0,
        };
        Ok(vec![("a".into(), Ok(usage))])
    };
    let timed_out = || -> ContainerReadings { Err(anyhow::anyhow!("timed out")) };
    for running in [true, false] {
        let mut usages = WorkspaceUsages::default();
        let start = Instant::now();
        let mut at = start;
        let mut call = |readings: Vec<ContainerReadings>| {
            for containers in readings {
                at += SAMPLE_INTERVAL;
                let processes = running.then(|| process(10, 1, "a", 0));
                usages.record(Ok(sample(at, processes)), containers);
            }
            assert!(at.duration_since(start) < crate::agent_peaks::NUDGE_INTERVAL);
            usages.rise_after_call(&space, at)
        };
        assert_eq!(call(vec![read(GIB)]), None);
        let missed_one = vec![timed_out(), read(5 * GIB)];
        assert_eq!(call(missed_one), Some(4 * GIB), "running: {running}");

        let past_stale = STALE.as_secs() / SAMPLE_INTERVAL.as_secs() + 1;
        let mut outage: Vec<_> = (0..past_stale).map(|_| timed_out()).collect();
        outage.push(read(9 * GIB));
        assert_eq!(call(outage), None);
        assert_eq!(call(vec![read(13 * GIB)]), None, "told within the hour");
    }
}

#[tokio::test(start_paused = true)]
async fn one_shot_runs_count_in_the_work_memory_in_the_slice_or_beside_it() {
    let found = [process(30, 1, "a", 0).0, process(31, 1, "a", 0).0];
    let reading = |pid: u32| Ok(Some(process(pid, 1, "a", 0).1.1));
    let oneshots = Oneshots::read(&found, reading, |pid| pid == 30).unwrap();
    assert_eq!(
        oneshots,
        Oneshots {
            memory_bytes: 2048,
            work_slice_bytes: 1024
        }
    );
    let start = Instant::now();
    let mut sampled = sample(start, [process(10, 1, "a", 0)]);
    sampled.oneshots = oneshots;
    let mut usages = WorkspaceUsages::default();
    usages.record(Ok(sampled), Ok(Vec::new()));
    assert_eq!(
        usages.memory(start),
        Some(SampledWork {
            all: 3072,
            outside_slice: 2048
        })
    );
}

#[tokio::test(start_paused = true)]
async fn a_sample_says_which_containers_it_missed() {
    let start = Instant::now();
    let mut usages = WorkspaceUsages::default();
    let mut record = |containers: ContainerReadings| {
        usages.record(Ok(sample(start, [process(10, 1, "a", 0)])), containers)
    };
    let failed = Ok(vec![("a".into(), Err(anyhow::anyhow!("no such project")))]);
    let missed = record(failed).unwrap();
    assert!(
        matches!(&missed[..], [MissedReading::Workspace(id, _)] if id.as_str() == "a"),
        "{missed:?}"
    );
    let unread = record(Err(anyhow::anyhow!("timed out"))).unwrap();
    assert!(
        matches!(&unread[..], [MissedReading::Runtime(_)]),
        "{unread:?}"
    );
    assert!(record(Ok(Vec::new())).is_none());
}

#[test]
fn a_missed_reading_names_its_workspace_as_shown() {
    let missed = MissedReading::Workspace(SpaceId::from("a"), "no such project".into());
    let text = missed.text(|id| SpaceSelector::shown(id, Some(4.into())));
    assert!(
        text.contains("workspace s4 (no such project)") && text.ends_with("--space s4"),
        "{text}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_space_s_usage_says_what_of_it_its_containers_hold() {
    let start = Instant::now();
    let mut usages = WorkspaceUsages::default();
    let containers = ContainerUsage {
        cpu_percent: 0.0,
        memory_bytes: 4096,
        outlasting_bytes: 0,
    };
    let readings = Ok(vec![("a".into(), Ok(containers))]);
    usages.record(Ok(sample(start, [process(10, 1, "a", 0)])), readings);
    let a = SpaceId::from("a".to_owned());
    let held = usages.containers(&a, start).map(|usage| usage.memory_bytes);
    assert_eq!(held, Some(4096));
    assert_eq!(usages.get(&a, start).unwrap().memory_bytes, 1024 + 4096);
}
