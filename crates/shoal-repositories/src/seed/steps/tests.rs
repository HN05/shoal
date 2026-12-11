use std::os::unix::process::ExitStatusExt as _;
use std::process::ExitStatus;
use std::time::Duration;

use shoal_core::process::usage::TreeUsage;

use super::BuildMemory;
use crate::stand_in::SeedBuilds;

#[test]
fn an_oom_kill_below_a_step_that_exits_by_itself_counts() {
    let admission = SeedBuilds::default().admission(&"repo".into());
    let memory = BuildMemory::new(&admission);
    // `cargo` exits 101 after the kernel killed a `rustc` below it.
    memory.step_ended(ExitStatus::from_raw(101 << 8), false, (Some(2), Some(3)));
    assert!(memory.oom_killed());
    assert!(!memory.cut_short());
}

#[tokio::test(start_paused = true)]
async fn a_later_step_s_cpu_counts_from_that_step_s_start() {
    let admission = SeedBuilds::default().admission(&"repo".into());
    let memory = BuildMemory::new(&admission);
    let used = |seconds| TreeUsage {
        memory: 1,
        cpu: Duration::from_secs(seconds),
        ..TreeUsage::default()
    };
    let mut first = memory.step_counter();
    tokio::time::advance(Duration::from_secs(55)).await;
    memory.add_read(used(55), &mut first);
    // The next step starts at the 60th second and uses a core for one.
    tokio::time::advance(Duration::from_secs(5)).await;
    let mut second = memory.step_counter();
    tokio::time::advance(Duration::from_secs(1)).await;
    memory.add_read(used(1), &mut second);
    let curve = memory.curve();
    let cores = curve.steps()[12].as_ref().and_then(|step| step.millicores);
    assert_eq!(cores, Some(1000));
}
