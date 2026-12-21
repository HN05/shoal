use shoal_protocol::{
    byte_counts::ByteCount,
    hub::Machine,
    model::{Bookings, CountedAt, MemoryAccount, Reservation, UseStep},
    state::QueueKind,
    time::UnixTime,
};

use super::*;

const GIB: u64 = 1 << 30;

fn machine(name: &str) -> Machine {
    Machine {
        id: name.into(),
        name: name.into(),
    }
}

fn account() -> MemoryAccount {
    MemoryAccount {
        at: UnixTime::EPOCH,
        total: ByteCount(64 * GIB),
        available: ByteCount(21 * GIB),
        warning_percent: 80,
        below_warning: ByteCount(51 * GIB),
        swap_covered: ByteCount(0),
        outside: None,
        outside_margin: ByteCount(0),
        limit_unused: None,
        unused: ByteCount(8 * GIB),
        bookings: Bookings::default(),
        left: ByteCount(8 * GIB),
        short: ByteCount(0),
    }
}

fn load(on: Option<&str>, here: bool) -> MachineLoad {
    MachineLoad {
        machine: on.map(machine),
        here,
        memory: Some(account()),
        used: Vec::new(),
    }
}

fn build(name: &str, on: Option<&str>) -> RunningBuild {
    RunningBuild {
        kind: QueueKind::Command,
        repository_id: "repo".into(),
        space_id: name.to_owned().into(),
        name: name.parse().unwrap(),
        runs: Some("test".into()),
        reservation: Reservation {
            holds: ByteCount(GIB),
            reserves: ByteCount(GIB),
            counted_at: CountedAt::Estimate,
        },
        end: None,
        machine: on.map(machine),
        repository: None,
    }
}

fn headings(queues: &Queues) -> Vec<String> {
    let lines = machine_load_lines(
        queues,
        &SpaceNumbers::new(),
        (UnixTime::EPOCH, Palette::stdout(true)),
    );
    (lines.into_iter())
        .filter(|line| line.starts_with(|first: char| first.is_ascii_uppercase()))
        .filter(|line| {
            ["Memory", "Use", "Running"]
                .iter()
                .any(|heading| line.starts_with(heading))
        })
        .map(|line| line.split(", read ").next().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn the_memory_heading_says_when_admission_read_the_memory() {
    let mut load = load(None, true);
    let read = UnixTime::from_seconds(1_797_818_400);
    load.memory = load.memory.map(|account| MemoryAccount {
        at: read,
        ..account
    });
    let queues = Queues {
        loads: vec![load],
        ..Queues::default()
    };
    let lines = machine_load_lines(&queues, &SpaceNumbers::new(), (read, Palette::stdout(true)));
    let heading = format!("Memory, read {}", read.local_minutes());
    assert_eq!(lines.first(), Some(&heading), "{lines:#?}");
}

#[test]
fn one_machine_lists_its_memory_then_its_builds_without_naming_itself() {
    let queues = Queues {
        loads: vec![load(None, true)],
        running: vec![build("ui", None)],
        ..Queues::default()
    };
    assert_eq!(headings(&queues), ["Memory", "Running"]);
}

#[test]
fn every_machine_of_a_hub_lists_its_memory_and_its_own_builds() {
    let queues = Queues {
        loads: vec![load(Some("laptop"), true), load(Some("desktop"), false)],
        running: vec![build("ui", None), build("api", Some("desktop"))],
        ..Queues::default()
    };
    let lines = machine_load_lines(
        &queues,
        &SpaceNumbers::new(),
        (UnixTime::EPOCH, Palette::stdout(true)),
    );
    assert_eq!(
        headings(&queues),
        [
            "Memory on laptop",
            "Running on laptop",
            "Memory on desktop",
            "Running on desktop"
        ]
    );
    let desktop = lines.iter().position(|line| line == "Running on desktop");
    let api = lines.iter().position(|line| line.contains("api"));
    assert_eq!(api, desktop.map(|at| at + 1), "{lines:#?}");
}

#[test]
fn a_machine_without_memory_protection_lists_its_use_without_a_memory_section() {
    let mut load = load(None, true);
    load.memory = None;
    load.used = vec![UseStep {
        at: UnixTime::EPOCH,
        cpu_busy_percent: Some(85),
        memory_used_percent: None,
        memory_peak_percent: None,
    }];
    let queues = Queues {
        loads: vec![load],
        ..Queues::default()
    };
    assert_eq!(headings(&queues), ["Use"]);
}
