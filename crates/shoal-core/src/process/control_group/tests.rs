use super::*;

const STAT: &str = "\
anon 133021696
file 15990784
kernel 8159232
shmem 0
file_mapped 6762496
inactive_anon 5943296
active_anon 126992384
inactive_file 7585792
active_file 8404992
unevictable 0
";

#[test]
fn a_group_counts_its_active_cache_and_leaves_out_its_inactive_cache() {
    let current = "158588928\n";
    let swapped = 95350784;
    let working_set = working_set_from(current, STAT, Some("95350784\n")).unwrap();
    // Of the 15990784 bytes of file cache, the 8404992 active ones count.
    assert_eq!(working_set, 158588928 - 7585792 + swapped);
    let in_memory = working_set_from(current, STAT, None).unwrap();
    assert_eq!(in_memory, working_set - swapped);
    assert!(working_set_from(current, "anon 133021696\nfile 15990784\n", None).is_err());
}

#[test]
fn a_group_without_its_cache_leaves_out_all_of_it_but_shared_memory() {
    let current = "158588928\n";
    assert_eq!(
        uncached_from(current, STAT).unwrap(),
        158588928 - 7585792 - 8404992
    );
    // Of 20000 bytes filed as cache, 5000 are shared memory.
    let shared = "file 20000\nshmem 5000\ninactive_file 7000\nactive_file 8000\n";
    assert_eq!(uncached_from("100000\n", shared).unwrap(), 100000 - 15000);
    let slab = format!("{shared}slab_reclaimable 3000\nslab_unreclaimable 1000\n");
    assert_eq!(
        uncached_from("100000\n", &slab).unwrap(),
        100000 - 15000 - 3000
    );
    assert!(uncached_from(current, "anon 133021696\n").is_err());
}

#[test]
fn what_outlasts_a_group_s_processes_is_its_swap_and_active_cache() {
    let group = tempfile::tempdir().unwrap();
    std::fs::write(group.path().join("memory.stat"), STAT).unwrap();
    // Without swap accounting, only the active cache outlasts them.
    assert_eq!(outlasting(group.path()).unwrap(), Some(8404992));
    std::fs::write(group.path().join("memory.swap.current"), "95350784\n").unwrap();
    assert_eq!(outlasting(group.path()).unwrap(), Some(8404992 + 95350784));
    assert_eq!(outlasting(&group.path().join("gone.scope")).unwrap(), None);
}

#[test]
fn a_group_reads_its_kills_until_it_is_gone() {
    let group = tempfile::tempdir().unwrap();
    let events = "low 0\nhigh 12\nmax 3\noom 2\noom_kill 2\noom_group_kill 1\n";
    std::fs::write(group.path().join("memory.events"), events).unwrap();
    assert_eq!(oom_kills(group.path()).unwrap(), Some(2));
    let gone = group.path().join("gone.scope");
    assert_eq!(oom_kills(&gone).unwrap(), None);
    assert_eq!(working_set(&gone).unwrap(), None);
}

#[test]
fn a_group_reads_where_the_kernel_throttles_it() {
    let group = tempfile::tempdir().unwrap();
    let high = group.path().join("memory.high");
    std::fs::write(&high, "1610612736\n").unwrap();
    assert_eq!(memory_high(group.path()).unwrap(), Some(1610612736));
    std::fs::write(&high, "max\n").unwrap();
    assert_eq!(memory_high(group.path()).unwrap(), Some(u64::MAX));
    assert_eq!(memory_high(&group.path().join("gone.scope")).unwrap(), None);
}

#[test]
fn a_pause_writes_the_groups_freeze_until_the_group_is_gone() {
    let group = tempfile::tempdir().unwrap();
    assert!(freeze(group.path(), true).unwrap());
    let frozen = std::fs::read_to_string(group.path().join("cgroup.freeze")).unwrap();
    assert_eq!(frozen, "1");
    assert!(freeze(group.path(), false).unwrap());
    let thawed = std::fs::read_to_string(group.path().join("cgroup.freeze")).unwrap();
    assert_eq!(thawed, "0");
    assert!(!freeze(&group.path().join("gone"), true).unwrap());
}

#[test]
fn a_reclaim_that_frees_less_than_asked_is_no_failure() {
    let partial = anyhow::Error::new(std::io::Error::from(std::io::ErrorKind::WouldBlock))
        .context("write memory.reclaim");
    assert!(partial_reclaim(&partial));
    let denied = anyhow::Error::new(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    assert!(!partial_reclaim(&denied));
}

#[test]
fn a_group_reads_its_cpu_time_until_it_is_gone() {
    let group = tempfile::tempdir().unwrap();
    let stat = "usage_usec 2500000\nuser_usec 2000000\nsystem_usec 500000\n";
    std::fs::write(group.path().join("cpu.stat"), stat).unwrap();
    assert_eq!(
        cpu_time(group.path()).unwrap(),
        Some(CpuTime {
            total: Duration::from_millis(2500),
            user: Some(Duration::from_secs(2)),
        })
    );
    assert_eq!(cpu_time(&group.path().join("gone.scope")).unwrap(), None);
}
