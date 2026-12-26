use super::*;
use crate::process::load::Memory;

const CALM: MemoryPressure = MemoryPressure {
    critical: None,
    stalled: None,
    warning: false,
    safe: true,
};

const WARNING: MemoryPressure = MemoryPressure {
    warning: true,
    safe: false,
    ..CALM
};

const STALLED: MemoryPressure = MemoryPressure {
    stalled: Some(shoal_protocol::test_support::pressure::FULL_STALL),
    ..WARNING
};

#[test]
fn a_level_repeats_only_after_a_while_and_a_higher_one_at_once() {
    let start = Instant::now();
    let second = Duration::from_secs(1);
    let mut log = PressureLog::default();
    assert_eq!(log.due(start, WARNING), Some(Level::Warning));
    assert_eq!(log.due(start + second, WARNING), None);
    assert_eq!(log.due(start + second * 2, STALLED), Some(Level::Stop));
    assert_eq!(log.due(start + second * 3, WARNING), None);
    assert_eq!(
        log.due(start + second * 2 + REPEAT, WARNING),
        Some(Level::Warning)
    );
    // Calm readings end the stretch, so the next pressure logs at once.
    assert_eq!(log.due(start + REPEAT * 2, CALM), None);
    assert_eq!(
        log.due(start + REPEAT * 2 + second, WARNING),
        Some(Level::Warning)
    );
}

#[test]
fn the_log_line_carries_the_figures_pressure_stands_on() {
    let reading = MemoryReading {
        memory: Memory {
            total: 1000,
            available: 70,
        },
        swap: Some(Memory {
            total: 2000,
            available: 1500,
        }),
        stall: Some(Stall {
            some_avg10: 45.5,
            some_avg60: 12.0,
            full_avg10: 30.25,
        }),
        swap_ins: None,
        flow: None,
        work: Some(WorkMemory::Read {
            memory: Memory {
                total: 500,
                available: 100,
            },
            in_use: Some(400),
            stall: None,
            throttled: false,
            flow: None,
        }),
        pressure: STALLED,
        native: None,
    };
    let text = describe(&reading, Some(120.4));
    for figure in [
        "93.0% in use",
        "swap 25.0% in use",
        "120 pages swapped in per second",
        "some 45.50% full 30.25%",
        "80.0% of its limit, no stall reading",
    ] {
        assert!(text.contains(figure), "{figure} missing from {text}");
    }
}

#[test]
fn the_log_line_leaves_out_swap_figures_it_did_not_read() {
    let reading = MemoryReading {
        memory: Memory {
            total: 1000,
            available: 70,
        },
        swap: None,
        stall: None,
        swap_ins: None,
        flow: None,
        work: None,
        pressure: STALLED,
        native: None,
    };
    let text = describe(&reading, None);
    assert!(!text.contains("swap"), "{text}");
}

#[test]
fn the_log_says_why_a_stall_counts_or_is_harmless() {
    let harmful = Pressure::Harmful {
        whose: Whose::Host,
        evidence: Evidence::ReadBack {
            returned: 600 << 20,
        },
    };
    let cases = [
        (harmful, "harmful, the machine is short: 600 MiB came back"),
        (
            Pressure::Harmless(Cause::OwnCap),
            "harmless: a control group is at a cap of its own",
        ),
        (
            Pressure::Unknown(Missing::Work),
            "counted as short: Shoal's work was not read",
        ),
    ];
    for (judged, text) in cases {
        assert!(verdict(judged).starts_with(text), "{}", verdict(judged));
    }
}
