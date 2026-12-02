use super::*;

#[test]
fn the_daemon_and_the_agents_outweigh_the_work() {
    assert!(weight(Tier::Daemon) > weight(Tier::Work));
    assert!(weight(Tier::Agent) > weight(Tier::Work));
}

/// This test process's nice value, which its children start at.
fn own_nice() -> libc::c_int {
    // SAFETY: getpriority takes no pointers.
    unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) }
}

/// The nice value a command of `tier` runs at, as `ps` reads it.
async fn started_nice(tier: Tier) -> libc::c_int {
    let mut command = tokio::process::Command::new("sh");
    command.args(["-c", "ps -o ni= -p $$"]);
    start_at(&mut command, tier);
    let output = command.output().await.unwrap();
    let printed = String::from_utf8(output.stdout).unwrap();
    printed.trim().parse().unwrap()
}

#[tokio::test]
async fn each_tier_starts_below_the_one_above_it() {
    let own = own_nice();
    let daemon = started_nice(Tier::Daemon).await;
    let agent = started_nice(Tier::Agent).await;
    let work = started_nice(Tier::Work).await;
    assert_eq!(daemon, own);
    assert_eq!(agent, own.max(5));
    assert_eq!(work, own.max(10));
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn only_the_work_starts_on_the_disks_lowest_priority() {
    use ioprio::*;
    let priority = |pid: u32| {
        // SAFETY: ioprio_get takes no pointers.
        unsafe { libc::syscall(libc::SYS_ioprio_get, WHO_PROCESS, pid as libc::c_int) }
    };
    let own = priority(0);
    let started = |tier: Tier| async move {
        let mut command = tokio::process::Command::new("sleep");
        command.arg("60").kill_on_drop(true);
        start_at(&mut command, tier);
        let child = command.spawn().unwrap();
        // The hook ran before exec, which spawn waits for.
        priority(child.id().unwrap())
    };
    assert_eq!(started(Tier::Agent).await, own);
    let lowest = libc::c_long::from((CLASS_BEST_EFFORT << CLASS_SHIFT) | LOWEST);
    let idle = own >> CLASS_SHIFT == libc::c_long::from(CLASS_IDLE);
    assert_eq!(started(Tier::Work).await, if idle { own } else { lowest });
}
