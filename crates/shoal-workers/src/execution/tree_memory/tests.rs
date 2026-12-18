use super::*;

fn write_kills(group: &Path, kills: u64) {
    let events = format!("oom 1\noom_kill {kills}\n");
    std::fs::write(group.join("memory.events"), events).unwrap();
}

#[tokio::test]
async fn a_command_counts_the_kills_in_its_control_group_while_it_ran() {
    let group = tempfile::tempdir().unwrap();
    write_kills(group.path(), 2);
    let usage = (watch::channel(0).0, watch::channel(0).0);
    let watch = Watch::start_in(
        std::process::id(),
        Some(group.path().to_owned()),
        usage,
        (CurveReads::default(), Vec::new()),
        None,
    );
    write_kills(group.path(), 3);
    assert_eq!(watch.finish().memory.unwrap().oom_kills, 1);
}

#[tokio::test]
async fn a_command_in_no_readable_control_group_counts_no_kills() {
    let group = tempfile::tempdir().unwrap();
    let usage = (watch::channel(0).0, watch::channel(0).0);
    let watch = Watch::start_in(
        std::process::id(),
        Some(group.path().to_owned()),
        usage,
        (CurveReads::default(), Vec::new()),
        None,
    );
    write_kills(group.path(), 3);
    assert_eq!(watch.finish().memory.unwrap().oom_kills, 0);
}

/// Holds `self.0` bytes outside the run's tree, or fails to read.
struct Simulator(Option<u64>);

impl MemoryOutside for Simulator {
    fn read(&mut self) -> anyhow::Result<u64> {
        self.0.ok_or_else(|| anyhow::anyhow!("ps failed"))
    }
}

#[test]
fn a_run_holds_what_each_reader_outside_its_tree_reads() {
    let mut outside: Outside = vec![
        Box::new(Simulator(Some(1 << 30))),
        Box::new(Simulator(None)),
        Box::new(Simulator(Some(1 << 20))),
    ];
    assert_eq!(read_outside(&mut outside), (1 << 30) + (1 << 20));
}

/// A `sleep` leading its own process group, as a command does.
fn command_group() -> std::process::Child {
    use std::os::unix::process::CommandExt as _;
    std::process::Command::new("sleep")
        .arg("30")
        .process_group(0)
        .spawn()
        .unwrap()
}

/// Whether the kernel lists `pid` as stopped by a signal.
#[cfg(target_os = "linux")]
fn stopped(pid: u32) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let state = stat.rsplit_once(") ").unwrap().1;
    state.starts_with('T')
}

/// Whether `ps` lists `pid` as stopped by a signal.
#[cfg(not(target_os = "linux"))]
fn stopped(pid: u32) -> bool {
    let output = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output();
    let state = shoal_subprocess::checked_output("ps", output).unwrap();
    state.trim_start().starts_with('T')
}

/// Whether `pid` comes to be stopped, or not, as `stops` says, within a
/// generous bound: a signal takes effect only once the kernel schedules
/// the process, after `kill` returns.
fn reaches_stopped(pid: u32, stops: bool) -> bool {
    let started = std::time::Instant::now();
    while stopped(pid) != stops {
        if started.elapsed() > Duration::from_secs(30) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

fn asked() -> PauseRequest {
    PauseRequest {
        reason: "higher-ranked work".into(),
        pause: 1,
    }
}

#[test]
fn a_frozen_tree_stops_its_group_until_it_resumes() {
    let mut child = command_group();
    let pid = child.id();
    let pauses = Pauses {
        pausing: Pausing::unheard(),
        freezes: true,
    };
    let mut read = Read {
        resident: 6 << 30,
        ..Read::default()
    };

    let settle = read.pause(pid, Some(asked()), &pauses);

    assert_eq!(settle.map(|settle| settle.held), Some(6 << 30));
    assert!(read.stands(1) && reaches_stopped(pid, true));
    assert!(read.pause(pid, None, &pauses).is_none());
    assert!(!read.stands(1) && reaches_stopped(pid, false));
    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn a_tree_that_does_not_freeze_never_stops_its_group() {
    let mut child = command_group();
    let pid = child.id();
    let pauses = Pauses {
        pausing: Pausing::unheard(),
        freezes: false,
    };
    let mut read = Read::default();

    assert!(read.pause(pid, Some(asked()), &pauses).is_none());
    assert!(!read.paused && !stopped(pid));
    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn a_paused_tree_holds_what_stays_in_ram_and_adds_no_peak() {
    let usage = TreeUsage {
        memory: 8 << 30,
        resident: 2 << 30,
        ..TreeUsage::default()
    };
    let mut read = Read {
        paused: true,
        ..Read::default()
    };
    assert_eq!(
        read.add(Duration::from_secs(1), usage.clone(), 1 << 30),
        (3 << 30, 6 << 30),
        "what the run holds outside its tree stays in RAM"
    );
    assert_eq!(read.peak, 0);
    read.paused = false;
    let running = read.add(Duration::from_secs(2), usage, 1 << 30);
    assert_eq!(
        running,
        (9 << 30, 9 << 30),
        "none of a running tree shows in RAM"
    );
    assert_eq!(read.peak, 9 << 30);
}
