use super::*;

#[test]
fn linux_readings_count_waited_children_and_resident_pages() {
    let stat = "42 (a (b) c) S 7 42 42 0 -1 4194560 1 2 3 4 \
                    100 50 20 30 20 0 1 0 999 1000 25 18446744073709551615";
    assert_eq!(
        linux_reading(&Stat::parse(42, stat), 100, 4096).unwrap(),
        Reading {
            parent: 7,
            cpu: 1_500_000_000,
            reaped: 500_000_000,
            memory: 25 * 4096,
            resident: 25 * 4096,
        }
    );
    assert!(linux_reading(&Stat::parse(42, "42 (a) S 7 42"), 100, 4096).is_err());
    assert!(linux_reading(&Stat::parse(42, &stat.replace(" 100 ", " x ")), 100, 4096).is_err());
}

#[test]
fn a_process_s_swapped_pages_come_from_its_status() {
    let status = "Name:\tcargo\nVmRSS:\t  2048 kB\nVmSwap:\t  1536 kB\nThreads:\t4\n";
    assert_eq!(vm_swap(status), Some(1536 * 1024));
    assert_eq!(vm_swap("Name:\tkthreadd\n"), None);
}

#[test]
fn a_tree_sums_each_process_s_memory_with_its_swap_its_resident_size_and_its_cpu_time() {
    let reading = |memory, cpu, reaped| Reading {
        parent: 1,
        cpu,
        reaped,
        memory,
        resident: memory / 2,
    };
    let programs = BTreeMap::from([("sh".to_owned(), 2)]);
    let usage = summed_usage(
        programs.clone(),
        [(reading(100, 5, 1), 20), (reading(300, 7, 0), 0)],
    );
    assert_eq!(
        usage,
        TreeUsage {
            memory: 420,
            resident: 200,
            cpu: Duration::from_nanos(13),
            programs,
        }
    );
}

#[test]
fn a_tree_counts_its_live_processes_and_nothing_once_they_ended() {
    use std::os::unix::process::CommandExt as _;
    let mut child = std::process::Command::new("sh")
        .args(["-c", "sleep 30 & wait"])
        .process_group(0)
        .spawn()
        .unwrap();
    let pid = child.id();
    // The shell starts its sleep a moment after it starts itself.
    let started = std::time::Instant::now();
    let both = |usage: &TreeUsage| usage.programs.values().sum::<u32>() == 2;
    let usage = loop {
        let usage = tree_usage(pid).unwrap();
        if both(&usage) || started.elapsed().as_secs() >= 30 {
            break usage;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert!(both(&usage), "{:?}", usage.programs);
    assert!(usage.memory > 0, "{usage:?}");
    let group = crate::process::pid(pid).unwrap();
    rustix::process::kill_process_group(group, rustix::process::Signal::KILL).unwrap();
    child.wait().unwrap();
    assert_eq!(tree_usage(pid).unwrap(), TreeUsage::default());
}
