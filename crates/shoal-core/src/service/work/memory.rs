//! Capping the work slice's memory.
use crate::process::work_slice::SLICE;

/// What the slice's memory may reach: above `high` the kernel throttles
/// and reclaims its work, and above `max` its OOM killer kills a process of
/// it, inside the slice only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cap {
    pub high: u64,
    pub max: u64,
}

impl Cap {
    /// The cap of a `limit` in bytes: throttled from the limit, killed only
    /// a twentieth above it, so throttling keeps work below the limit and
    /// kills are a last resort.
    pub fn of(limit: u64) -> Self {
        Self {
            high: limit,
            max: limit.saturating_add(limit / 20),
        }
    }
}

/// Cap the slice's memory at `cap`, or lift its cap without one, unless it
/// has that cap already. Whether the slice had another cap, which it
/// changed.
pub async fn cap_memory(cap: Option<Cap>) -> anyhow::Result<bool> {
    super::set_properties(SLICE, &properties(cap)).await
}

/// The slice's properties that give it `cap`, as `systemctl show` prints
/// them and `set-property` takes them.
fn properties(cap: Option<Cap>) -> [String; 2] {
    let value = |bytes: Option<u64>| bytes.map_or_else(|| "infinity".to_owned(), |b| b.to_string());
    [
        format!("MemoryHigh={}", value(cap.map(|cap| cap.high))),
        format!("MemoryMax={}", value(cap.map(|cap| cap.max))),
    ]
}

#[cfg(test)]
mod tests;
