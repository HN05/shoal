use super::*;

#[test]
fn the_stop_order_spreads_from_the_first_score_to_the_last() {
    assert_eq!(scores(0), Vec::<i16>::new());
    assert_eq!(scores(1), [FIRST]);
    assert_eq!(scores(2), [FIRST, LAST]);
    assert_eq!(scores(5), [900, 875, 850, 825, 800]);
}

/// The index of the process the kernel's OOM killer takes among
/// `processes`, each its RSS and swap in bytes with its score, on a machine of
/// `total` bytes of RAM and swap, as `oom_badness` in `mm/oom_kill.c` ranks
/// them.
fn kernel_victim(processes: &[(u64, i16)], total: u64) -> usize {
    let badness = |(bytes, score): (u64, i16)| {
        i128::from(bytes) + i128::from(score) * i128::from(total) / 1000
    };
    (0..processes.len())
        .max_by_key(|index| badness(processes[*index]))
        .unwrap()
}

#[test]
fn the_first_oom_kill_takes_the_largest_of_shoals_processes() {
    const MB: u64 = 1_000_000;
    // An OOM's task dump: 32 GB of RAM, 16 GB of swap, and a Git snapshot
    // the daemon started holding 22.2 GB with 2.6 GB swapped.
    let total = 48_000 * MB;
    let rustc = (960 * MB, FIRST);
    let claude = (200 * MB, FIRST);
    let zellij = (3 * MB, FIRST);
    let git = (24_800 * MB, LAST);
    let processes = [rustc, claude, zellij, git];
    assert_eq!(kernel_victim(&processes, total), 3);
}

#[test]
fn only_a_transient_scope_of_its_own_counts_as_a_commands_scope() {
    let scope = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/run-p42-i43.scope\n";
    assert_eq!(
        transient_scope(scope),
        Some("user.slice/user-1000.slice/user@1000.service/app.slice/run-p42-i43.scope")
    );
    let service = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/shoal.service\n";
    assert_eq!(transient_scope(service), None);
    let named = "0::/user.slice/user-1000.slice/user@1000.service/shoal.slice/shoal-work.slice/shoal-s-1.scope\n";
    assert!(transient_scope(named).is_some());
    let terminal = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-rex.scope\n";
    assert_eq!(transient_scope(terminal), None);
    assert_eq!(transient_scope("1:name=systemd:/run-p1-i1.scope\n"), None);
    // A scope the daemon itself runs in, as a shell's, is not the job's.
    assert_eq!(own_scope(scope, service), transient_scope(scope));
    assert_eq!(own_scope(scope, scope), None);
}

#[test]
fn a_command_starts_at_the_last_score() {
    assert_eq!(START_SCORE, LAST.to_string().as_bytes());
}

#[cfg(target_os = "linux")]
#[test]
fn a_score_is_written_only_where_it_changes() {
    let pid = std::process::id();
    let own = read(pid).unwrap();
    assert!(!set(pid, own).unwrap());
    let raised = own.max(LAST) + 1;
    if raised > 1000 {
        return;
    }
    assert!(set(pid, raised).unwrap());
    assert_eq!(read(pid).unwrap(), raised);
}

#[cfg(target_os = "linux")]
#[test]
fn a_scoped_process_is_scored_only_while_it_runs_in_its_scope() {
    let pid = std::process::id();
    let groups = std::fs::read_to_string("/proc/self/cgroup").unwrap();
    let Some(own) = unified(&groups) else {
        return;
    };
    let own = Path::new("/sys/fs/cgroup").join(own);
    let raised = read(pid).unwrap().max(LAST) + 1;
    if raised > 1000 {
        return;
    }
    assert!(!set_in_scope(pid, Path::new("/sys/fs/cgroup/elsewhere.scope"), raised).unwrap());
    assert!(set_in_scope(pid, &own, raised).unwrap());
    assert_eq!(read(pid).unwrap(), raised);
}
