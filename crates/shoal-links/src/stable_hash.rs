/// Fixed here, never seeded per process, so every machine and release ranks
/// machines alike.
pub(crate) fn stable_hash(key: &str, machine: &str) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let bytes = (key.bytes()).chain([0]).chain(machine.bytes());
    bytes.fold(OFFSET, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(PRIME)
    })
}
