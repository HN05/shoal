//! What one container uses, from the Engine API's stats sample of it,
//! computed as `docker stats` computes it.
use std::collections::HashMap;

use serde::Deserialize;
use shoal_daemon_base::containers::ContainerUsage;

/// One answer of `GET /containers/{id}/stats?stream=false`. Docker leaves out
/// a field that is zero, and Podman sends `null` for what it does not read, so
/// every field defaults.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Sample {
    cpu_stats: Cpu,
    /// The reading before `cpu_stats`, which the runtime takes for a sample
    /// that does not stream.
    precpu_stats: Cpu,
    memory_stats: Memory,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Cpu {
    cpu_usage: CpuUsage,
    /// The host's CPU time in nanoseconds, over all its cores.
    #[serde(deserialize_with = "or_default")]
    system_cpu_usage: u64,
    #[serde(deserialize_with = "or_default")]
    online_cpus: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct CpuUsage {
    /// The container's CPU time in nanoseconds.
    #[serde(deserialize_with = "or_default")]
    total_usage: u64,
    /// Its CPU time on each core, where the cgroup counts it so.
    #[serde(deserialize_with = "or_default")]
    percpu_usage: Vec<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Memory {
    #[serde(deserialize_with = "or_default")]
    usage: u64,
    /// The cgroup's memory counters, which hold its page cache.
    #[serde(deserialize_with = "or_default")]
    stats: HashMap<String, u64>,
}

/// A value, or its default for `null`.
fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

/// What `sample` says its container uses: CPU over the time between its two
/// readings, as a percent of one core, and memory without the inactive page
/// cache, which the kernel reclaims first.
pub(super) fn usage(sample: &Sample) -> ContainerUsage {
    ContainerUsage {
        cpu_percent: cpu_percent(&sample.cpu_stats, &sample.precpu_stats),
        memory_bytes: memory_bytes(&sample.memory_stats),
        outlasting_bytes: outlasting_bytes(&sample.memory_stats),
    }
}

fn cpu_percent(now: &Cpu, before: &Cpu) -> f64 {
    let container = (now.cpu_usage.total_usage as f64) - (before.cpu_usage.total_usage as f64);
    let system = (now.system_cpu_usage as f64) - (before.system_cpu_usage as f64);
    let cores = match now.online_cpus {
        0 => now.cpu_usage.percpu_usage.len() as f64,
        cores => f64::from(cores),
    };
    if container > 0.0 && system > 0.0 {
        container / system * cores * 100.0
    } else {
        0.0
    }
}

/// cgroup v1 names the inactive cache `total_inactive_file`, and v2
/// `inactive_file`. What the container swapped out counts at full size, as
/// a job's peak counts it.
fn memory_bytes(memory: &Memory) -> u64 {
    let below_usage =
        |name| (memory.stats.get(name).copied()).filter(|inactive| *inactive < memory.usage);
    let inactive = below_usage("total_inactive_file").or_else(|| below_usage("inactive_file"));
    let resident = memory.usage - inactive.unwrap_or(0);
    resident.saturating_add(swap_bytes(memory).unwrap_or(0))
}

/// What of its memory the container's removal frees no RAM of: what it
/// swapped out and its active page cache, which cgroup v1 names
/// `total_active_file` and v2 `active_file`.
fn outlasting_bytes(memory: &Memory) -> u64 {
    let stat = |name| memory.stats.get(name).copied();
    let active = stat("total_active_file").or_else(|| stat("active_file"));
    (active.unwrap_or(0)).saturating_add(swap_bytes(memory).unwrap_or(0))
}

/// What the container swapped out, where its stats say: cgroup v1 counts
/// it with swap accounting on, and v2's stats leave it out.
fn swap_bytes(memory: &Memory) -> Option<u64> {
    (memory
        .stats
        .get("total_swap")
        .or_else(|| memory.stats.get("swap")))
    .copied()
}

impl Sample {
    /// The CPU time the container has used.
    pub(super) fn cpu_time(&self) -> std::time::Duration {
        std::time::Duration::from_nanos(self.cpu_stats.cpu_usage.total_usage)
    }

    /// Whether its stats say what the container swapped out.
    pub(super) fn reports_swap(&self) -> bool {
        swap_bytes(&self.memory_stats).is_some()
    }
}

#[cfg(test)]
mod tests;
