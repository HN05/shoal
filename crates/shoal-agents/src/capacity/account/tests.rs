use std::time::Duration;

use super::*;
use crate::capacity::{Activity, Room, room, sample};

const GIB: u64 = 1 << 30;
const MINUTE: Duration = Duration::from_secs(60);

fn reading(work: Option<load::WorkMemory>) -> load::MemoryReading {
    load::MemoryReading {
        memory: load::Memory {
            total: 64 * GIB,
            available: 21 * GIB,
        },
        swap: None,
        stall: None,
        swap_ins: None,
        work,
        pressure: load::MemoryPressure {
            critical: None,
            stalled: None,
            warning: false,
            safe: true,
        },
        native: None,
    }
}

/// Shoal's work holds `in_use` under a limit of `total`, `available` of it
/// free.
fn work(total: u64, available: u64, in_use: u64) -> load::WorkMemory {
    load::WorkMemory::Read {
        memory: load::Memory { total, available },
        in_use: Some(in_use),
        stall: None,
    }
}

/// Two agents that just started, a build with 3 GiB yet to use of its
/// central prediction and 1 GiB of margin left, and a settled agent.
fn busy() -> Agents {
    Agents::count([
        Activity::Starting(MINUTE),
        Activity::Starting(MINUTE),
        Activity::Running {
            age: 10 * MINUTE,
            memory: Some(2 * GIB),
        },
        Activity::Measured {
            expected: Some(6 * GIB),
            margin: GIB,
            using: 2 * GIB,
        },
    ])
}

/// The room [`room`] leaves for new work beside `agents` under `memory`,
/// once the stagger has passed.
fn room_left(memory: &MemoryRead, reserve: Reserve, agents: Agents) -> Option<u64> {
    let settings = Overload::default();
    let sample = sample(&[], &settings, (memory, reserve), &Default::default());
    let agents = Agents {
        newest: None,
        ..agents
    };
    match room(&sample, agents, &settings) {
        Room::Free { memory, .. } => Some(memory),
        _ => None,
    }
}

#[test]
fn the_account_books_what_the_running_work_has_yet_to_use_and_leaves_the_room() {
    let settings = Overload::default();
    let reserve = Reserve {
        covered: GIB,
        outside: 2 * GIB,
    };
    let memory = MemoryRead::Read(reading(Some(work(64 * GIB, 50 * GIB, 14 * GIB))));
    let account = account((&memory, reserve), busy(), &settings, UnixTime::EPOCH).unwrap();
    let bookings = account.bookings;
    assert_eq!(
        (bookings.starting_agents, bookings.agent_start.0),
        (2, 2 * GIB)
    );
    assert_eq!((bookings.builds.0, bookings.margins.0), (3 * GIB, GIB));
    assert_eq!(account.outside, Some(ByteCount(29 * GIB)));
    let below = account.below_warning.0;
    let in_use = 43 * GIB;
    assert_eq!(account.unused.0, below - in_use + GIB - 2 * GIB);
    assert_eq!(account.left.0 + bookings.total(), account.unused.0);
    assert_eq!(
        Some(account.left.0),
        room_left(&memory, reserve, busy()),
        "{account:?}"
    );
}

#[test]
fn bookings_past_what_is_unused_leave_nothing_and_say_by_how_much() {
    let settings = Overload::default();
    // Shoal's limit leaves 2 GiB below its warning threshold.
    let limit = 20 * GIB;
    let warning = u64::from(settings.warning.memory_used_percent);
    let available = limit - (limit * warning / 100 - 2 * GIB);
    let memory = MemoryRead::Read(reading(Some(work(limit, available, 14 * GIB))));
    let account = account(
        (&memory, Reserve::default()),
        busy(),
        &settings,
        UnixTime::EPOCH,
    );
    let account = account.unwrap();
    assert_eq!(account.limit_unused, Some(ByteCount(2 * GIB)));
    assert_eq!(account.unused.0, 2 * GIB);
    assert_eq!(account.left.0, 0);
    assert_eq!(account.short.0, account.bookings.total() - 2 * GIB);
    assert_eq!(room_left(&memory, Reserve::default(), busy()), Some(0));
}

#[test]
fn no_reading_and_an_unread_work_give_no_account() {
    let settings = Overload::default();
    let unread = MemoryRead::Read(reading(Some(load::WorkMemory::Unread)));
    for memory in [MemoryRead::Off, MemoryRead::Failed, unread] {
        let account = account(
            (&memory, Reserve::default()),
            busy(),
            &settings,
            UnixTime::EPOCH,
        );
        assert_eq!(account, None, "{memory:?}");
    }
}
