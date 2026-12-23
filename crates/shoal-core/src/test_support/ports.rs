use std::{
    ops::Range,
    sync::{Mutex, PoisonError},
};

#[cfg(test)]
mod tests;

/// Ports below every platform's ephemeral range, where no outgoing connection
/// or bind to port 0 of a parallel test takes a port between a test's choice
/// and its bind.
const BELOW_EPHEMERAL: Range<u16> = 20_000..30_000;

/// The port this process last handed out. Its tests run in parallel and bind
/// their ports later, so `available` alone accepts a port again until then.
static LAST: Mutex<Option<u16>> = Mutex::new(None);

/// The first port below the ephemeral range that `available` accepts,
/// searched from an offset per process, and after the port this process last
/// handed out, so that parallel tests pick different ports.
pub fn free_port(available: impl FnMut(u16) -> bool) -> u16 {
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let offset = last.map_or_else(process_offset, offset_after);
    let port = free_port_from(offset, available);
    *last = Some(port);
    port
}

fn offset_after(port: u16) -> u16 {
    (port - BELOW_EPHEMERAL.start + 1) % width()
}

fn width() -> u16 {
    BELOW_EPHEMERAL.end - BELOW_EPHEMERAL.start
}

fn process_offset() -> u16 {
    u16::try_from(std::process::id() % u32::from(width())).expect("the offset fits the range")
}

fn free_port_from(offset: u16, mut available: impl FnMut(u16) -> bool) -> u16 {
    let start = BELOW_EPHEMERAL.start + offset;
    (start..BELOW_EPHEMERAL.end)
        .chain(BELOW_EPHEMERAL.start..start)
        .find(|&port| available(port))
        .expect("a free port below the ephemeral range")
}
