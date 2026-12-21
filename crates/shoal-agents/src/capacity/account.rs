//! The memory account `shoal queue` lists: the arithmetic behind the room
//! [`super::room`] leaves, line by line.
use shoal_protocol::{
    byte_counts::ByteCount,
    model::{Bookings, MemoryAccount},
    time::UnixTime,
};

use super::{Agents, MemoryRead, Reserve, below_warning, memory_room, outside_margin};
use crate::config::overload::Overload;
use crate::process::load;

/// How admission counts `memory` beside `agents`, keeping `reserve` free,
/// as read `at`: none without a reading, or where the work's own reading
/// failed and admission counts no room.
pub fn account(
    (memory, reserve): (&MemoryRead, Reserve),
    agents: Agents,
    settings: &Overload,
    at: UnixTime,
) -> Option<MemoryAccount> {
    let MemoryRead::Read(reading) = memory else {
        return None;
    };
    let limit_room = match reading.work {
        Some(load::WorkMemory::Read { memory, .. }) => Some(memory_room(memory, settings)),
        Some(load::WorkMemory::Unread) => return None,
        None => None,
    };
    let outside_margin = outside_margin(reading, reserve);
    let machine_room = (memory_room(reading.memory, settings).saturating_add(reserve.covered))
        .saturating_sub(outside_margin);
    let limit_unused = limit_room.filter(|limit| *limit < machine_room);
    let unused = limit_unused.unwrap_or(machine_room);
    let bookings = bookings(agents);
    let booked = bookings.total();
    Some(MemoryAccount {
        at,
        total: ByteCount(reading.memory.total),
        available: ByteCount(reading.memory.available),
        warning_percent: settings.warning.memory_used_percent,
        below_warning: ByteCount(below_warning(reading.memory.total, settings)),
        swap_covered: ByteCount(reserve.covered),
        outside: reading.outside_work().map(ByteCount),
        outside_margin: ByteCount(outside_margin),
        limit_unused: limit_unused.map(ByteCount),
        unused: ByteCount(unused),
        bookings,
        left: ByteCount(unused.saturating_sub(booked)),
        short: ByteCount(booked.saturating_sub(unused)),
    })
}

/// What `agents` book beyond what the reading shows, as
/// [`Agents::reserved_memory`] sums it.
fn bookings(agents: Agents) -> Bookings {
    Bookings {
        starting_agents: agents.warming,
        agent_start: ByteCount(agents.agent_memory()),
        jobs: ByteCount(agents.job_reservation),
        builds: ByteCount(agents.command_reservation),
        margins: ByteCount(agents.margin_reserve),
    }
}

#[cfg(test)]
mod tests;
