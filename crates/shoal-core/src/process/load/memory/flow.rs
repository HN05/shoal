//! What Linux counts of memory it evicted and read back, which tells a
//! shortage from other causes of memory stall.
#[cfg(any(target_os = "linux", test))]
use std::path::Path;

/// Counts since boot, or since the work slice was made.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Flow {
    /// Rises whenever the kernel evicts memory because the machine ran out of
    /// free memory, or the work reached its cap. What another control group
    /// evicts at a cap of its own does not count.
    pub evictions: u64,
    /// The bytes evicted for that.
    pub reclaimed: u64,
    /// The bytes evicted for any reason, `reclaimed` included, such as
    /// another control group meeting a cap of its own.
    pub reclaimed_in_all: u64,
    /// The bytes evicted that were read back.
    pub returned: u64,
    /// The times a task waited for the kernel to compact memory.
    pub compactions: u64,
}

/// The machine's, from `/proc/vmstat`'s `text`. `allocstall` and the counts of
/// `kswapd` leave out control groups at their own caps. Those of direct
/// reclaim include them only since Linux 7.1, while `pgsteal_anon` and
/// `pgsteal_file` count every group before and since. None where a count is missing.
#[cfg(any(target_os = "linux", test))]
pub(super) fn of_machine(text: &str) -> Option<Flow> {
    let stalls = (text.lines())
        .filter(|line| line.starts_with("allocstall_"))
        .map(|line| line.split_whitespace().nth(1)?.parse::<u64>().ok())
        .reduce(|one, other| one?.checked_add(other?))??;
    Some(Flow {
        evictions: stalls.checked_add(count(text, "pgscan_kswapd")?)?,
        reclaimed: bytes(count(text, "pgsteal_kswapd")?)?,
        reclaimed_in_all: pages(text, "pgsteal_anon", "pgsteal_file")?,
        returned: returned(text)?,
        compactions: count(text, "compact_stall").unwrap_or(0),
    })
}

/// The work slice `group`'s. `memory.events` would add those of the groups
/// below it at caps of their own. None where a count is missing.
#[cfg(any(target_os = "linux", test))]
pub(super) fn of_work(group: &Path) -> Option<Flow> {
    let events = std::fs::read_to_string(group.join("memory.events.local")).ok()?;
    let stat = std::fs::read_to_string(group.join("memory.stat")).ok()?;
    let reclaimed = pages(&stat, "pgsteal_kswapd", "pgsteal_direct")?;
    Some(Flow {
        evictions: count(&events, "high")?.checked_add(count(&events, "max")?)?,
        reclaimed,
        reclaimed_in_all: reclaimed,
        returned: returned(&stat)?,
        compactions: 0,
    })
}

#[cfg(any(target_os = "linux", test))]
fn returned(text: &str) -> Option<u64> {
    pages(text, "workingset_refault_anon", "workingset_refault_file")
}

/// The bytes of the pages that `text` counts under `one` and `other`.
#[cfg(any(target_os = "linux", test))]
fn pages(text: &str, one: &str, other: &str) -> Option<u64> {
    bytes(count(text, one)?.checked_add(count(text, other)?)?)
}

#[cfg(any(target_os = "linux", test))]
fn bytes(pages: u64) -> Option<u64> {
    pages.checked_mul(u64::try_from(rustix::param::page_size()).ok()?)
}

#[cfg(any(target_os = "linux", test))]
fn count(text: &str, name: &str) -> Option<u64> {
    text.lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))?
        .trim()
        .parse()
        .ok()
}

#[cfg(test)]
mod tests;
