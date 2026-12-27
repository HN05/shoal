use super::*;

const LEVELS: MemoryLevels = MemoryLevels {
    stop: MemoryLevel {
        used_percent: 95,
        stall_percent: 10,
    },
    warning: MemoryLevel {
        used_percent: 85,
        stall_percent: 5,
    },
    recovery: MemoryLevel {
        used_percent: 80,
        stall_percent: 2,
    },
};

const CALM: Stall = Stall {
    some_avg10: 0.0,
    some_avg60: 0.0,
    full_avg10: 0.0,
};

fn meminfo(available: u64) -> String {
    format!(
        "MemTotal: 10000 kB\nMemFree: 1 kB\nMemAvailable: {available} kB\nSwapTotal: 18000 kB\nSwapFree: 18000 kB\n"
    )
}

const SWAPS_HEADER: &str = "Filename\t\t\t\tType\t\tSize\t\tUsed\t\tPriority\n";

fn swaps(used: u64) -> String {
    format!(
        "{SWAPS_HEADER}/dev/zram0                              partition\t8000\t\t8000\t\t100\n/swapfile                               file\t\t10000\t\t{used}\t\t-2\n"
    )
}

#[test]
fn memory_is_ram_with_reclaimable_cache_available() {
    assert_eq!(
        linux_memory(&meminfo(500)).unwrap(),
        Memory {
            total: 10000 * 1024,
            available: 500 * 1024,
        }
    );
    for reading in [
        "MemTotal: 0 kB\nMemAvailable: 0 kB",
        "MemTotal: 10 kB\nMemAvailable: 11 kB",
        "MemTotal: 10 kB",
        "MemTotal: 10 MB\nMemAvailable: 0 kB",
        "MemTotal: x kB\nMemAvailable: 0 kB",
    ] {
        assert!(linux_memory(reading).is_err(), "{reading}");
    }
}

#[test]
fn mac_memory_counts_app_wired_and_compressed_pages_in_use() {
    let devmini = PageCounts {
        internal: 421_417,
        purgeable: 1_410,
        wired: 188_475,
        occupied_by_compressor: 71_126,
    };
    let page = 16_384;
    let total = 1_048_576 * page;
    assert_eq!(
        mac_memory(total, page, devmini).unwrap(),
        Memory {
            total,
            available: 368_968 * page,
        }
    );
    let past_total = PageCounts {
        wired: 2 * 1_048_576,
        ..devmini
    };
    assert_eq!(mac_memory(total, page, past_total).unwrap().available, 0);
    assert!(mac_memory(0, page, devmini).is_err());
}

proptest::proptest! {
    #![proptest_config(crate::test_support::properties::config())]

    #[test]
    fn swap_never_changes_the_machines_memory(
        total in 1..1u64 << 40,
        available_share in 0..=100u64,
        swap_total in 0..1u64 << 40,
        swap_free_share in 0..=100u64,
    ) {
        let available = total * available_share / 100;
        let ram = format!("MemTotal: {total} kB\nMemAvailable: {available} kB\n");
        let swap_free = swap_total * swap_free_share / 100;
        let with_swap = format!("{ram}SwapTotal: {swap_total} kB\nSwapFree: {swap_free} kB\n");
        proptest::prop_assert_eq!(
            linux_memory(&with_swap).unwrap(),
            linux_memory(&ram).unwrap()
        );
    }
}

#[test]
fn swap_reads_disk_and_zram_together_and_none_without_any() {
    assert_eq!(
        linux_swap(&meminfo(500)).unwrap(),
        Some(Memory {
            total: 18000 * 1024,
            available: 18000 * 1024,
        })
    );
    let none = "MemTotal: 10 kB\nMemAvailable: 5 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n";
    assert_eq!(linux_swap(none).unwrap(), None);
    for reading in [
        "SwapTotal: 10 kB\nSwapFree: 11 kB",
        "SwapTotal: 10 kB",
        "SwapFree: 10 kB",
    ] {
        assert!(linux_swap(reading).is_err(), "{reading}");
    }
}

#[test]
fn only_zram_devices_count_as_zram() {
    assert!(is_zram("/dev/zram0") && is_zram("/dev/zram12"));
    for name in ["/dev/zram", "/dev/zramx", "/dev/sda2", "/swap/zram0"] {
        assert!(!is_zram(name), "{name}");
    }
}

#[test]
fn stall_reads_both_lines_of_the_pressure_file() {
    let text = "some avg10=7.45 avg60=3.69 avg300=12.02 total=217359613\nfull avg10=4.85 avg60=5.98 avg300=8.70 total=146533902\n";
    assert_eq!(
        linux_stall(text).unwrap(),
        Stall {
            some_avg10: 7.45,
            some_avg60: 3.69,
            full_avg10: 4.85,
        }
    );
    for text in [
        "some avg10=7.45 avg60=3.69 avg300=12.02 total=1",
        "some avg10=7.45 avg300=12.02 total=1\nfull avg10=4.85 avg60=5.98",
        "some avg10=nan avg60=3.69\nfull avg10=4.85 avg60=5.98",
        "some avg10=100.01 avg60=3.69\nfull avg10=4.85 avg60=5.98",
        "some avg10=x avg60=3.69\nfull avg10=4.85 avg60=5.98",
    ] {
        assert!(linux_stall(text).is_err(), "{text}");
    }
}

#[test]
fn only_swap_on_disk_without_zram_takes_a_paused_commands_memory() {
    let disk_only = format!("{SWAPS_HEADER}/swapfile file 10000 4000 -2\n");
    assert_eq!(pausable_swap(&disk_only).unwrap(), 6000 * 1024);
    assert_eq!(pausable_swap(&swaps(4000)).unwrap(), 0, "beside zram");
    assert_eq!(pausable_swap(SWAPS_HEADER).unwrap(), 0);
    for swaps in [
        format!("{SWAPS_HEADER}/swapfile file 10 11 -2"),
        format!("{SWAPS_HEADER}/swapfile file 10"),
        format!("{SWAPS_HEADER}/swapfile file x 0 -2"),
    ] {
        assert!(pausable_swap(&swaps).is_err(), "{swaps}");
    }
}

#[test]
fn stall_warns_stops_and_holds_recovery_apart_from_memory_in_use() {
    let memory = linux_memory(&meminfo(9000)).unwrap();
    let pressure = |stall| pressure(memory, Some(stall), &LEVELS, Measured::Machine);
    assert_eq!(
        pressure(CALM),
        MemoryPressure {
            critical: None,
            stalled: None,
            warning: false,
            safe: true,
        }
    );
    let some = pressure(Stall {
        some_avg10: 50.0,
        ..CALM
    });
    assert!(!some.warning && some.stalled.is_none() && some.safe);
    let warned = pressure(Stall {
        full_avg10: 5.0,
        ..CALM
    });
    assert!(warned.warning && warned.stalled.is_none());
    let full = pressure(Stall {
        full_avg10: 10.0,
        ..CALM
    });
    assert_eq!(
        (full.stalled, full.critical),
        (
            Some(PressureReading::FullStall {
                of: Measured::Machine,
                value: Percent::try_from(10.0).unwrap(),
                threshold: 10,
            }),
            None
        )
    );
    // Recovery waits for stall over a minute to fall below its level, though
    // the ten-second averages have calmed.
    let lingering = pressure(Stall {
        some_avg60: 2.0,
        ..CALM
    });
    assert!(!lingering.safe && !lingering.warning);
}

#[test]
fn memory_in_use_past_its_stop_level_names_its_reading() {
    let used = Memory {
        total: 1000,
        available: 40,
    };
    let pressure = pressure(used, None, &LEVELS, Measured::Work);
    assert_eq!(
        pressure.critical,
        Some(PressureReading::InUse {
            of: Measured::Work,
            value: Percent::try_from(96.0).unwrap(),
            threshold: 95,
        })
    );
}

#[test]
fn a_thrashing_machine_under_full_load_warns_and_then_stops() {
    let mut settings = crate::config::overload::Overload::default();
    settings.follow_load(crate::config::overload::Load::Full, &toml::Table::new());
    let memory = linux_memory(&meminfo(5700)).unwrap();
    let pressure = |stall| {
        pressure(
            memory,
            Some(stall),
            &settings.memory_levels(),
            Measured::Machine,
        )
    };
    // Zram thrashing at 43% in use: some tasks stall 21% of the time and
    // every task 8.7%.
    let thrashing = pressure(Stall {
        some_avg10: 21.0,
        some_avg60: 22.0,
        full_avg10: 8.7,
    });
    assert!(thrashing.warning && !thrashing.safe && thrashing.stalled.is_none());
    let worse = pressure(Stall {
        some_avg10: 25.0,
        some_avg60: 23.0,
        full_avg10: 10.9,
    });
    assert!(worse.stalled.is_some() && worse.critical.is_none());
}

#[test]
fn this_machine_reports_its_memory() {
    let reading = memory(&LEVELS, None, 0).unwrap();
    assert!(
        reading.memory.available <= reading.memory.total,
        "{reading:?}"
    );
}

#[test]
fn work_past_its_limit_presses_however_calm_the_machine() {
    // A test build reads no slice, so the sampled use counts.
    let work = |sampled| WorkLimit {
        limit: 1000,
        sampled,
    };
    let sampled = SampledWork {
        all: 2000,
        outside_slice: 2000,
    };
    let reading = memory(&LEVELS, Some(work(Some(sampled))), 0).unwrap();
    let Some(WorkMemory::Read { memory: used, .. }) = reading.work else {
        panic!("{reading:?}");
    };
    assert_eq!(used.available, 0);
    let pressure = reading.pressure;
    assert!(pressure.critical.is_some() && pressure.warning && !pressure.safe);
    let unread = memory(&LEVELS, Some(work(None)), 0).unwrap();
    let machine = memory(&LEVELS, None, 0).unwrap();
    assert_eq!(unread.work, Some(WorkMemory::Unread));
    assert!(!unread.pressure.safe);
    assert_eq!(unread.pressure.critical, machine.pressure.critical);
}

#[test]
fn the_work_counts_the_swap_paused_commands_hold_as_unused() {
    let work = WorkLimit {
        limit: 1000,
        sampled: Some(SampledWork {
            all: 800,
            outside_slice: 800,
        }),
    };
    let reading = memory(&LEVELS, Some(work), 300).unwrap();
    let Some(WorkMemory::Read { memory: used, .. }) = reading.work else {
        panic!("{reading:?}");
    };
    assert_eq!(used.available, 500);
}

#[test]
fn swap_ins_come_from_vmstat() {
    let text = "pgpgout 77\npswpin 1234\npswpout 5678\n";
    assert_eq!(vmstat_swap_ins(text), Some(1234));
    assert_eq!(vmstat_swap_ins("pswpout 5678\n"), None);
    assert_eq!(vmstat_swap_ins("pswpin x\n"), None);
}

#[test]
fn the_swap_in_rate_counts_pages_per_second_and_none_for_a_falling_count() {
    use std::time::Duration;
    assert_eq!(swap_in_rate(100, 400, Duration::from_secs(2)), Some(150.0));
    assert_eq!(swap_in_rate(400, 400, Duration::from_secs(2)), Some(0.0));
    assert_eq!(swap_in_rate(400, 100, Duration::from_secs(2)), None);
    assert_eq!(swap_in_rate(100, 400, Duration::ZERO), None);
}

#[test]
fn memory_outside_the_work_is_the_machines_less_the_works() {
    let calm = MemoryPressure {
        critical: None,
        stalled: None,
        warning: false,
        safe: true,
    };
    let reading = |available, work| MemoryReading {
        memory: Memory {
            total: 10_000,
            available,
        },
        swap: None,
        stall: None,
        swap_ins: None,
        flow: None,
        work,
        pressure: calm,
        native: None,
    };
    // The work's limit counts 4_000, of which 1_000 is swap or page cache.
    let work = WorkMemory::Read {
        memory: Memory {
            total: 6_000,
            available: 2_000,
        },
        in_use: Some(3_000),
        stall: None,
        throttled: false,
        flow: None,
    };
    assert_eq!(reading(3_000, Some(work)).outside_work(), Some(4_000));
    // A work reading past the machine's, as a process tree's sum can be,
    // leaves nothing outside.
    assert_eq!(reading(8_000, Some(work)).outside_work(), Some(0));
    assert_eq!(reading(3_000, None).outside_work(), None);
    // A footprint that counts swapped pages tells nothing of RAM.
    let footprint = WorkMemory::Read {
        memory: Memory {
            total: 6_000,
            available: 2_000,
        },
        in_use: None,
        stall: None,
        throttled: false,
        flow: None,
    };
    assert_eq!(reading(3_000, Some(footprint)).outside_work(), None);
    let unread = Some(WorkMemory::Unread);
    assert_eq!(reading(3_000, unread).outside_work(), None);
}

#[test]
fn zram_beside_disk_swap_counts_as_zram() {
    assert!(lists_zram(&swaps(0)));
    let disk = format!("{SWAPS_HEADER}/swapfile file 10000 0 -2\n");
    assert!(!lists_zram(&disk));
    assert!(!lists_zram(SWAPS_HEADER));
}

#[test]
fn swap_on_disk_and_zram_are_sized_apart_whatever_is_used() {
    let sizes = SwapSizes {
        disk: 10_000 << 10,
        zram: 8000 << 10,
    };
    assert_eq!(swap_sizes_in(&swaps(0)).unwrap(), sizes);
    assert_eq!(swap_sizes_in(&swaps(4000)).unwrap(), sizes);
    let none = swap_sizes_in(SWAPS_HEADER).unwrap();
    assert_eq!(none, SwapSizes::default());
}
