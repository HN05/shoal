use anyhow::{Context, Result, ensure};

#[cfg(target_os = "macos")]
use crate::process::sysctl;

mod work;

pub use work::{SampledWork, WorkLimit};

/// Memory in bytes: all of it, and what new work can use without pushing
/// other memory out. On Linux the machine's is RAM alone, so swap never
/// counts as room for new work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
}

impl Memory {
    pub fn used_percent(self) -> f64 {
        let used = self.total.saturating_sub(self.available);
        used as f64 * 100.0 / self.total.max(1) as f64
    }

    fn used_at_least(self, percent: u8) -> bool {
        u128::from(self.available) * 100
            <= u128::from(self.total) * u128::from(100u8.saturating_sub(percent))
    }
}

/// Where overload protection acts on memory, in percent: the share of memory
/// in use, and on Linux the share of time tasks stall waiting for memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MemoryLevel {
    pub(crate) used_percent: u8,
    pub(crate) stall_percent: u8,
}

/// The memory levels at which overload protection stops work, warns agents
/// and lets stopped agents recover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryLevels {
    pub(crate) stop: MemoryLevel,
    pub(crate) warning: MemoryLevel,
    pub(crate) recovery: MemoryLevel,
}

/// How one memory reading stands against [`MemoryLevels`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryPressure {
    /// Memory in use is past its stop level, or macOS reports critical
    /// pressure: work stops at once.
    pub critical: bool,
    /// Every task stalls on memory past its stop level, which stops work
    /// once it has held.
    pub stalled: bool,
    /// Past a warning level.
    pub warning: bool,
    /// Below every recovery level.
    pub safe: bool,
}

impl MemoryPressure {
    /// The pressure of two readings together: past a level where either
    /// is, and safe only where both are.
    fn or(self, other: Self) -> Self {
        Self {
            critical: self.critical || other.critical,
            stalled: self.stalled || other.stalled,
            warning: self.warning || other.warning,
            safe: self.safe && other.safe,
        }
    }
}

/// One reading of the machine's memory and its pressure, with Shoal's
/// work's against the user's limit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MemoryReading {
    pub memory: Memory,
    /// The machine's swap, disk and zram together, as `total` and what is
    /// free of it; none without swap, or off Linux. No level reads it.
    pub swap: Option<Memory>,
    /// The machine's stall; none without pressure stall information.
    pub stall: Option<Stall>,
    /// The pages swapped in since boot; none off Linux, or where the
    /// kernel does not count them.
    pub swap_ins: Option<u64>,
    /// Shoal's work against the user's limit; none without a limit.
    pub work: Option<WorkMemory>,
    /// The machine's and the work's together.
    pub pressure: MemoryPressure,
}

/// Shoal's work's memory against the user's limit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WorkMemory {
    /// The limit as `total` and what the work leaves of it, with the work
    /// slice's stall where the kernel reports it.
    Read {
        memory: Memory,
        stall: Option<Stall>,
    },
    /// The work could not be read, as without a current usage sample.
    Unread,
}

/// Read the machine's memory and its pressure, and with `work` Shoal's
/// work's against its limit, which counts as the machine's own: pressure is
/// past a level where either is. Work that cannot be read leaves the
/// machine's pressure to act on, but nothing safe to recover on.
/// `set_aside` is the swap on disk that paused commands hold, which the
/// work's reading counts as unused: those pages wait for their command's
/// resume. The machine's needs no such help, since pages in swap leave RAM.
pub fn memory(
    levels: &MemoryLevels,
    work: Option<WorkLimit>,
    set_aside: u64,
) -> Result<MemoryReading> {
    let machine = machine(levels)?;
    let Some(work) = work else {
        return Ok(machine);
    };
    Ok(match work.read(set_aside) {
        Ok((used, stall)) => MemoryReading {
            work: Some(WorkMemory::Read {
                memory: used,
                stall,
            }),
            pressure: machine.pressure.or(pressure(used, stall, levels)),
            ..machine
        },
        Err(_) => MemoryReading {
            work: Some(WorkMemory::Unread),
            pressure: MemoryPressure {
                safe: false,
                ..machine.pressure
            },
            ..machine
        },
    })
}

/// Read RAM and swap in use, and the stall where the kernel reports it.
#[cfg(target_os = "linux")]
fn machine(levels: &MemoryLevels) -> Result<MemoryReading> {
    let text = std::fs::read_to_string("/proc/meminfo").context("read memory availability")?;
    let memory = linux_memory(&text)?;
    let stall = read_stall("/proc/pressure/memory".as_ref())?;
    Ok(MemoryReading {
        memory,
        swap: linux_swap(&text)?,
        stall,
        swap_ins: read_swap_ins(),
        work: None,
        pressure: pressure(memory, stall, levels),
    })
}

/// The machine's RAM in bytes, without swap.
#[cfg(target_os = "linux")]
pub fn ram() -> Result<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").context("read memory availability")?;
    meminfo_bytes(&text, "MemTotal:")
}

/// The bytes the line `name` of `/proc/meminfo`'s `text` reports.
#[cfg(any(target_os = "linux", test))]
fn meminfo_bytes(text: &str, name: &str) -> Result<u64> {
    let line = text
        .lines()
        .find_map(|line| line.strip_prefix(name))
        .with_context(|| format!("missing {name} in memory reading"))?;
    let mut fields = line.split_whitespace();
    let value: u64 = fields.next().context("missing memory value")?.parse()?;
    ensure!(
        fields.next() == Some("kB") && fields.next().is_none(),
        "invalid memory units"
    );
    value.checked_mul(1024).context("memory reading overflow")
}

/// The memory stall the kernel reports in the pressure file `path`, `None`
/// without PSI: a kernel built without it, or booted with `psi=0`, has no
/// pressure file.
#[cfg(target_os = "linux")]
fn read_stall(path: &std::path::Path) -> Result<Option<Stall>> {
    match std::fs::read_to_string(path) {
        Ok(text) => linux_stall(&text).map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("read {}", path.display())),
    }
}

/// The bytes of swap on disk free now, where a paused command's memory can
/// go: none without swap on disk, or off Linux, where Shoal cannot push
/// another process's memory out.
#[cfg(target_os = "linux")]
pub fn disk_swap_free() -> Result<u64> {
    pausable_swap(&read_swaps()?)
}

/// The free swap on disk that `/proc/swaps`'s `text` lists for paused
/// commands: none beside a zram device. A scope's swap reading does not
/// tell zram pages from those on disk, and the kernel fills zram first, so
/// a pause there frees no RAM that Shoal could count.
#[cfg(any(target_os = "linux", test))]
fn pausable_swap(text: &str) -> Result<u64> {
    let names = text
        .lines()
        .skip(1)
        .filter_map(|line| line.split_whitespace().next());
    let zram = names.into_iter().any(is_zram);
    Ok(if zram { 0 } else { disk_swap_free_in(text)? })
}

#[cfg(not(target_os = "linux"))]
pub fn disk_swap_free() -> Result<u64> {
    Ok(0)
}

/// The swap devices and files `/proc/swaps` lists, empty for a kernel built
/// without swap, which has no such file.
#[cfg(target_os = "linux")]
fn read_swaps() -> Result<String> {
    match std::fs::read_to_string("/proc/swaps") {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error).context("read /proc/swaps"),
    }
}

/// The total and available RAM that `/proc/meminfo`'s `meminfo` reports.
/// `MemAvailable` counts reclaimable cache as free.
#[cfg(any(target_os = "linux", test))]
fn linux_memory(meminfo: &str) -> Result<Memory> {
    let read = |name: &str| meminfo_bytes(meminfo, name);
    let total = read("MemTotal:")?;
    let available = read("MemAvailable:")?;
    ensure!(
        total > 0 && available <= total,
        "invalid memory availability"
    );
    Ok(Memory { total, available })
}

/// The swap that `/proc/meminfo`'s `meminfo` reports, as [`Memory`]: none
/// without swap. It counts zram with disk swap, since a full zram device
/// brings the OOM killer as surely as a full disk.
#[cfg(any(target_os = "linux", test))]
fn linux_swap(meminfo: &str) -> Result<Option<Memory>> {
    let read = |name: &str| meminfo_bytes(meminfo, name);
    let total = read("SwapTotal:")?;
    let free = read("SwapFree:")?;
    ensure!(free <= total, "invalid swap availability");
    Ok((total > 0).then_some(Memory {
        total,
        available: free,
    }))
}

/// The pages swapped in since boot, from `/proc/vmstat`. Nothing decides on
/// them yet, so a failed reading gives none rather than failing the memory
/// reading.
#[cfg(target_os = "linux")]
fn read_swap_ins() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/vmstat").ok()?;
    vmstat_swap_ins(&text)
}

/// The `pswpin` count of `/proc/vmstat`'s `text`.
#[cfg(any(target_os = "linux", test))]
fn vmstat_swap_ins(text: &str) -> Option<u64> {
    text.lines()
        .find_map(|line| line.strip_prefix("pswpin "))?
        .trim()
        .parse()
        .ok()
}

/// The pages swapped in per second between two counts of them, `previous`
/// and `current`, taken `elapsed` apart: none for a count that fell, as
/// after a counter reset, or for no time between them.
pub fn swap_in_rate(previous: u64, current: u64, elapsed: std::time::Duration) -> Option<f64> {
    let pages = current.checked_sub(previous)?;
    let seconds = elapsed.as_secs_f64();
    (seconds > 0.0).then(|| pages as f64 / seconds)
}

/// The bytes free on the swap on disk that `/proc/swaps`'s `text` lists,
/// leaving out zram devices, which keep what they swap in RAM.
#[cfg(any(target_os = "linux", test))]
fn disk_swap_free_in(text: &str) -> Result<u64> {
    let mut free = 0u64;
    // The first line names the columns.
    for line in text.lines().skip(1).filter(|line| !line.trim().is_empty()) {
        let mut fields = line.split_whitespace();
        let (Some(name), Some(_kind), Some(size), Some(used)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            anyhow::bail!("invalid swap line {line:?}");
        };
        let kib = |value: &str| -> Result<u64> {
            let value: u64 = value.parse()?;
            value.checked_mul(1024).context("swap reading overflow")
        };
        let (size, used) = (kib(size)?, kib(used)?);
        ensure!(used <= size, "invalid swap use of {name}");
        if is_zram(name) {
            continue;
        }
        free = free
            .checked_add(size - used)
            .context("swap reading overflow")?;
    }
    Ok(free)
}

/// Whether the swap `name` is a zram device, `/dev/zram0` and on.
#[cfg(any(target_os = "linux", test))]
fn is_zram(name: &str) -> bool {
    name.strip_prefix("/dev/zram")
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// The share of time, in percent, that tasks stalled waiting for memory:
/// some of them over ten seconds and over a minute, and all of them over ten
/// seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stall {
    pub some_avg10: f64,
    pub some_avg60: f64,
    pub full_avg10: f64,
}

/// The stall `/proc/pressure/memory`'s `text` reports.
#[cfg(any(target_os = "linux", test))]
fn linux_stall(text: &str) -> Result<Stall> {
    let averages = |kind: &str| -> Result<[f64; 2]> {
        let line = text
            .lines()
            .find_map(|line| line.strip_prefix(kind)?.strip_prefix(' '))
            .with_context(|| format!("missing {kind} memory stall"))?;
        let average = |name: &str| -> Result<f64> {
            let value: f64 = line
                .split_whitespace()
                .find_map(|field| field.strip_prefix(name)?.strip_prefix('='))
                .with_context(|| format!("missing {kind} {name} memory stall"))?
                .parse()?;
            ensure!(
                (0.0..=100.0).contains(&value),
                "invalid memory stall {value}"
            );
            Ok(value)
        };
        Ok([average("avg10")?, average("avg60")?])
    };
    let [some_avg10, some_avg60] = averages("some")?;
    let [full_avg10, _] = averages("full")?;
    Ok(Stall {
        some_avg10,
        some_avg60,
        full_avg10,
    })
}

/// How `memory` and `stall`, `None` without PSI, stand against `levels`:
/// either signal past its level counts.
fn pressure(memory: Memory, stall: Option<Stall>, levels: &MemoryLevels) -> MemoryPressure {
    let stalled = |average: fn(&Stall) -> f64, percent: u8| {
        stall.is_some_and(|stall| average(&stall) >= f64::from(percent))
    };
    MemoryPressure {
        critical: memory.used_at_least(levels.stop.used_percent),
        stalled: stalled(|stall| stall.full_avg10, levels.stop.stall_percent),
        warning: memory.used_at_least(levels.warning.used_percent)
            || stalled(|stall| stall.full_avg10, levels.warning.stall_percent),
        safe: !memory.used_at_least(levels.recovery.used_percent)
            && !stalled(|stall| stall.some_avg60, levels.recovery.stall_percent),
    }
}

/// macOS's native pressure level alone decides, whatever `levels` say:
/// critical stops at once, and only normal is safe.
#[cfg(target_os = "macos")]
fn machine(_levels: &MemoryLevels) -> Result<MemoryReading> {
    let level = native_level()?;
    Ok(MemoryReading {
        memory: native_memory()?,
        swap: None,
        stall: None,
        swap_ins: None,
        work: None,
        pressure: MemoryPressure {
            critical: level == 4,
            stalled: false,
            warning: level != 1,
            safe: level == 1,
        },
    })
}

#[cfg(target_os = "macos")]
pub fn ram() -> Result<u64> {
    sysctl::read(c"hw.memsize")
}

/// macOS reports the percentage of memory available beside its pressure level.
#[cfg(target_os = "macos")]
fn native_memory() -> Result<Memory> {
    let total: u64 = sysctl::read(c"hw.memsize")?;
    let level: std::ffi::c_int = sysctl::read(c"kern.memorystatus_level")?;
    ensure!(
        total > 0 && (0..=100).contains(&level),
        "invalid memory availability"
    );
    Ok(Memory {
        total,
        available: (u128::from(total) * level as u128 / 100) as u64,
    })
}

/// macOS's memory pressure level: 1 normal, 2 warning, 4 critical.
#[cfg(target_os = "macos")]
fn native_level() -> Result<std::ffi::c_int> {
    let level: std::ffi::c_int =
        sysctl::read(c"kern.memorystatus_vm_pressure_level").context("read memory pressure")?;
    ensure!(
        matches!(level, 1 | 2 | 4),
        "unknown memory pressure level {level}"
    );
    Ok(level)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn ram() -> Result<u64> {
    anyhow::bail!("memory monitoring is unsupported on this platform")
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn machine(_levels: &MemoryLevels) -> Result<MemoryReading> {
    anyhow::bail!("memory monitoring is unsupported on this platform")
}

#[cfg(test)]
mod tests;
