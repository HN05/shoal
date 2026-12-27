use super::*;
use crate::process::load::Memory;

#[tokio::test]
async fn the_latest_overlaps_stand_for_a_week_on_the_same_memory() {
    let fixture = crate::stand_in::Fixture::new().await;
    let agents = &fixture.agents;
    let start = UnixTime::from_seconds(1_798_000_000);
    let day = Duration::from_secs(24 * 60 * 60);
    for (days, hurt) in [(0, true), (1, true), (2, false), (3, true)] {
        let overlap = Overlapped {
            at: start + day * days,
            hurt,
        };
        agents
            .keep_measured(move |measured| measured.overlapped(overlap))
            .await;
    }
    let hurt = |days| agents.measured().unwrap().hurt(start + day * days);
    assert_eq!(hurt(3), [true, false, true], "the oldest gave way");
    assert_eq!(hurt(8), [false, true]);
    assert_eq!(hurt(10), [false; 0]);

    agents.host.set_memory(Memory {
        total: 64 << 30,
        available: 64 << 30,
    });
    assert_eq!(hurt(3), [false; 0], "the RAM changed");
}

#[test]
fn a_reboot_leaves_the_memory_the_same_and_a_new_module_or_swap_does_not() {
    let machine = Machine {
        ram: 30 << 30,
        disk_swap: 16 << 30,
        zram: 8 << 30,
    };
    let reserves_more = Machine {
        ram: machine.ram - (256 << 20),
        zram: machine.zram - (128 << 20),
        ..machine
    };
    assert!(machine.is(&reserves_more) && reserves_more.is(&machine));
    let module = machine.ram + (4 << 30);
    for other in [
        Machine {
            ram: module,
            ..machine
        },
        Machine {
            disk_swap: 0,
            ..machine
        },
        Machine { zram: 0, ..machine },
    ] {
        assert!(!machine.is(&other) && !other.is(&machine), "{other:?}");
    }
}
