//! What each tier gets of the machine, as `docs/design/protection.md` says.
use shoal_protocol::executions::Tier;

/// The CPU and I/O weight of `tier`'s control group on Linux, against its
/// siblings: the daemon's service against the work slice, and the agents'
/// slice against their work's.
pub(crate) fn weight(tier: Tier) -> u32 {
    match tier {
        Tier::Daemon | Tier::Agent => 1000,
        Tier::Work => 100,
    }
}

#[cfg(test)]
mod tests;
