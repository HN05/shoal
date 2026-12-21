use shoal_protocol::{
    byte_counts::ByteCount,
    model::{Bookings, MemoryAccount, UseStep},
    time::UnixTime,
};

use super::*;

const GIB: u64 = 1 << 30;

fn account() -> MemoryAccount {
    let bookings = Bookings {
        starting_agents: 2,
        agent_start: ByteCount(2 * GIB),
        jobs: ByteCount(0),
        builds: ByteCount(3 * GIB),
        margins: ByteCount(GIB),
    };
    MemoryAccount {
        at: UnixTime::EPOCH,
        total: ByteCount(64 * GIB),
        available: ByteCount(21 * GIB),
        warning_percent: 80,
        below_warning: ByteCount(51 * GIB),
        swap_covered: ByteCount(0),
        outside: Some(ByteCount(29 * GIB)),
        outside_margin: ByteCount(2 * GIB),
        limit_unused: None,
        unused: ByteCount(6 * GIB),
        bookings,
        left: ByteCount(0),
        short: ByteCount(2 * GIB),
    }
}

#[test]
fn the_account_steps_from_free_ram_to_what_bookings_leave_new_work() {
    assert_eq!(
        memory_account_lines(&account()),
        [
            "21.0 GiB of 64.0 GiB RAM available, 43.0 GiB in use",
            "  51.0 GiB below the 80% warning, less the 43.0 GiB in use",
            "- 2.0 GiB kept for memory outside Shoal, now 29.0 GiB, to grow",
            "= 6.0 GiB unused",
            "- 4.0 GiB booked by 2 starting agents, 2.0 GiB each",
            "- 3.0 GiB that running commands and seed builds have yet to use",
            "- 1.0 GiB for their margins, pooled, which they use last",
            "= 0 B left for new work, bookings pass it by 2.0 GiB",
        ]
    );
}

#[test]
fn a_limit_on_shoal_s_work_names_what_it_leaves() {
    let account = MemoryAccount {
        limit_unused: Some(ByteCount(6 * GIB)),
        ..account()
    };
    let lines = memory_account_lines(&account);
    assert!(
        lines.contains(&"= 6.0 GiB unused under the memory limit on Shoal's work".to_owned()),
        "{lines:#?}"
    );
}

const HOUR: u64 = 60 * 60;

fn step(ago: u64, cpu: u8, memory: u8) -> UseStep {
    UseStep {
        at: UnixTime::from_seconds(10 * 24 * HOUR as i64) - std::time::Duration::from_secs(ago),
        cpu_busy_percent: Some(cpu),
        memory_used_percent: Some(memory),
        memory_peak_percent: Some(memory + 5),
    }
}

fn now() -> UnixTime {
    UnixTime::from_seconds(10 * 24 * HOUR as i64)
}

#[test]
fn use_sums_up_each_window_the_steps_reach_back_to() {
    // Busy for the last hour, idle five hours before that, and an idle
    // night before.
    let used = [
        step(20 * HOUR, 0, 20),
        step(3 * HOUR, 0, 40),
        step(HOUR / 2, 90, 80),
    ];
    assert_eq!(
        use_lines(&used, now()),
        [
            "CPU busy 90% over the last hour, 45% over 6 hours, 30% over the day",
            "RAM in use 80% over the last hour, 60% over 6 hours, 47% over the day, at most 85%",
        ]
    );
}

#[test]
fn a_short_history_names_only_the_windows_it_fills() {
    let used = [step(2 * HOUR, 10, 30), step(HOUR / 2, 30, 50)];
    let lines = use_lines(&used, now());
    assert_eq!(
        lines[0],
        "CPU busy 30% over the last hour, 20% over 6 hours"
    );
    assert!(use_lines(&[], now()).is_empty());
}
