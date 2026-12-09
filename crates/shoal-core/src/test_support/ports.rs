use std::ops::Range;

#[cfg(test)]
mod tests;

/// Ports below every platform's ephemeral range, where no outgoing connection
/// or bind to port 0 of a parallel test takes a port between a test's choice
/// and its bind.
const BELOW_EPHEMERAL: Range<u16> = 20_000..30_000;

/// The first port below the ephemeral range that `available` accepts,
/// searched from an offset per process so that parallel tests pick
/// different ports.
pub fn free_port(available: impl FnMut(u16) -> bool) -> u16 {
    free_port_from(process_offset(), available)
}

fn process_offset() -> u16 {
    let width = u32::from(BELOW_EPHEMERAL.end - BELOW_EPHEMERAL.start);
    u16::try_from(std::process::id() % width).expect("the offset fits the range")
}

fn free_port_from(offset: u16, mut available: impl FnMut(u16) -> bool) -> u16 {
    let start = BELOW_EPHEMERAL.start + offset;
    (start..BELOW_EPHEMERAL.end)
        .chain(BELOW_EPHEMERAL.start..start)
        .find(|&port| available(port))
        .expect("a free port below the ephemeral range")
}
