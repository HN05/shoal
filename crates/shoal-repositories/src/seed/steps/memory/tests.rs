use std::os::unix::process::ExitStatusExt as _;
use std::process::ExitStatus;
use std::time::Duration;

use shoal_core::process::usage::TreeUsage;

use super::{BuildMemory, killed_between};
use crate::stand_in::SeedBuilds;

#[test]
fn an_oom_kill_below_a_step_that_exits_by_itself_counts() {
    let admission = SeedBuilds::default().admission(&"repo".into());
    let memory = BuildMemory::new(&admission).unwrap();
    // `cargo` exits 101 after the kernel killed a `rustc` below it.
    memory.step_ended(ExitStatus::from_raw(101 << 8), false, true);
    assert!(memory.oom_killed());
    assert!(!memory.cut_short());
}

#[test]
fn a_kill_counts_only_where_its_group_counted_one_more() {
    assert!(killed_between((Some(2), Some(3))));
    assert!(!killed_between((Some(3), Some(3))));
    assert!(!killed_between((None, Some(3))));
    assert!(!killed_between((Some(2), None)));
}

#[tokio::test(start_paused = true)]
async fn a_later_step_s_cpu_counts_from_that_step_s_start() {
    let admission = SeedBuilds::default().admission(&"repo".into());
    let memory = BuildMemory::new(&admission).unwrap();
    let used = |seconds| TreeUsage {
        memory: 1,
        cpu: Duration::from_secs(seconds),
        ..TreeUsage::default()
    };
    let mut first = memory.step_counter();
    tokio::time::advance(Duration::from_secs(55)).await;
    memory.add_read(used(55).into(), &mut first);
    // The next step starts at the 60th second and uses a core for one.
    tokio::time::advance(Duration::from_secs(5)).await;
    let mut second = memory.step_counter();
    tokio::time::advance(Duration::from_secs(1)).await;
    memory.add_read(used(1).into(), &mut second);
    let curve = memory.curve();
    let cores = curve.steps()[12].as_ref().and_then(|step| step.millicores);
    assert_eq!(cores, Some(1000));
}

#[test]
fn a_controlled_seed_build_reports_its_tokens_and_records_its_jobs() {
    let builds = SeedBuilds::default();
    *builds.jobserver_grants.lock().unwrap() = Some(tokio::sync::watch::channel(0).0);
    let admission = builds.admission(&"repo".into());
    let memory = BuildMemory::new(&admission).unwrap();
    memory.grant(2);
    let granted = shoal_protocol::runs::Tokens {
        granted: 2,
        circulating: 2,
        idle: 2,
    };
    assert_eq!(*builds.jobserver_holds.lock().unwrap(), [granted]);
    let mut cpu = memory.step_counter();
    memory.add_read(TreeUsage::default().into(), &mut cpu);
    let curve = memory.curve();
    let jobs = curve.steps()[0].as_ref().and_then(|step| step.concurrency);
    assert_eq!(jobs, Some(1), "two idle tokens run no job");
}

#[test]
fn an_uncontrolled_seed_build_records_no_jobs() {
    let admission = SeedBuilds::default().admission(&"repo".into());
    let memory = BuildMemory::new(&admission).unwrap();
    let mut cpu = memory.step_counter();
    memory.add_read(TreeUsage::default().into(), &mut cpu);
    let curve = memory.curve();
    assert_eq!(
        curve.steps()[0].as_ref().and_then(|step| step.concurrency),
        None
    );
}

#[test]
fn scoped_peak_counts_swap_and_excludes_inactive_files() {
    let dir = tempfile::tempdir().unwrap();
    for (file, value) in [
        ("memory.current", "1000"),
        ("memory.stat", "inactive_file 300\nactive_file 150\n"),
        ("memory.swap.current", "50"),
        ("cpu.stat", "usage_usec 23\n"),
    ] {
        std::fs::write(dir.path().join(file), value).unwrap();
    }
    let sample = super::sample(std::process::id(), Some(dir.path())).unwrap();
    assert_eq!((sample.swapped, sample.cached), (50, 150));
    assert_eq!(sample.usage.cpu, Duration::from_micros(23));
    let admission = SeedBuilds::default().admission(&"repo".into());
    let memory = BuildMemory::new(&admission).unwrap();
    memory.add_read(sample, &mut memory.step_counter());
    assert_eq!(memory.peak(), 750);
}
