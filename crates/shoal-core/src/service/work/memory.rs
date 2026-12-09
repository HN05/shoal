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
    /// `limit` is in bytes. Work is killed only a twentieth above it, so
    /// throttling keeps work below the limit and kills are a last resort.
    pub fn of(limit: u64) -> Self {
        Self {
            high: limit,
            max: limit.saturating_add(limit / 20),
        }
    }
}

pub async fn cap_memory(cap: Option<Cap>) -> anyhow::Result<bool> {
    super::set_properties(SLICE, &properties(cap)).await
}

fn properties(cap: Option<Cap>) -> [String; 2] {
    let value = |bytes: Option<u64>| bytes.map_or_else(|| "infinity".to_owned(), |b| b.to_string());
    [
        format!("MemoryHigh={}", value(cap.map(|cap| cap.high))),
        format!("MemoryMax={}", value(cap.map(|cap| cap.max))),
    ]
}

#[cfg(test)]
mod tests;
