use anyhow::{Context, Result, ensure};
use shoal_protocol::model::NativePressure;
use shoal_protocol::pressure::{Measured, Percent, PressureReading};

#[cfg(target_os = "macos")]
use crate::process::sysctl;

mod flow;
mod work;

pub use flow::Flow;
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
    pub fn used(self) -> u64 {
        self.total.saturating_sub(self.available)
    }

    pub fn used_percent(self) -> f64 {
        self.used() as f64 * 100.0 / self.total.max(1) as f64
    }

    fn used_at_least(self, percent: u8) -> bool {
        u128::from(self.available) * 100
            <= u128::from(self.total) * u128::from(100u8.saturating_sub(percent))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MemoryLevel {
    pub(crate) used_percent: u8,
    pub(crate) stall_percent: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryLevels {
    pub(crate) stop: MemoryLevel,
    pub(crate) warning: MemoryLevel,
    pub(crate) recovery: MemoryLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryPressure {
    /// The reading of memory in use past its stop level, or macOS's
    /// critical pressure: work stops at once.
    pub critical: Option<PressureReading>,
    /// The reading of every task stalling on memory past its stop level,
    /// which stops work once it has held.
    pub stalled: Option<PressureReading>,
    pub warning: bool,
    pub safe: bool,
}

impl MemoryPressure {
    /// Whether a reading is past its stop level, whether or not a stall
    /// has held long enough to stop work.
    pub fn past_stop(self) -> bool {
        self.critical.is_some() || self.stalled.is_some()
    }

    /// The pressure of two readings together: past a level where either
    /// is, with this one's reading first, and safe only where both are.
    fn or(self, other: Self) -> Self {
        Self {
            critical: self.critical.or(other.critical),
            stalled: self.stalled.or(other.stalled),
            warning: self.warning || other.warning,
            safe: self.safe && other.safe,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MemoryReading {
    pub memory: Memory,
    /// The machine's swap, disk and zram together, as `total` and what is
    /// free of it; none without swap, or off Linux. No level reads it.
    pub swap: Option<Memory>,
    pub stall: Option<Stall>,
    /// The pages swapped in since boot; none off Linux, or where the kernel
    /// does not count them.
    pub swap_ins: Option<u64>,
    /// None off Linux, or where the kernel does not count it.
    pub flow: Option<Flow>,
    pub work: Option<WorkMemory>,
    pub pressure: MemoryPressure,
    /// The level past normal that macOS reports, which there decides the
    /// machine's pressure in place of Shoal's levels; none where it reads
    /// normal or those levels decide.
    pub native: Option<NativePressure>,
}

impl MemoryReading {
    /// The pressure of the machine and of the work apart, the work's none
    /// where it was not read.
    pub fn by_side(&self, levels: &MemoryLevels) -> (MemoryPressure, Option<MemoryPressure>) {
        let work = match self.work {
            Some(WorkMemory::Read { memory, stall, .. }) => {
                Some(pressure(memory, stall, levels, Measured::Work))
            }
            Some(WorkMemory::Unread) | None => None,
        };
        // macOS's own level decides the machine's there, whatever `levels` say.
        match cfg!(target_os = "macos") {
            true => (self.pressure, work),
            false => (
                pressure(self.memory, self.stall, levels, Measured::Machine),
                work,
            ),
        }
    }

    /// This reading without the stall of the machine or of the work where
    /// `machine` or `work` says that memory is to spare there, its pressure
    /// read against `levels` anew.
    #[must_use]
    pub fn heeding(self, levels: &MemoryLevels, machine: bool, work: bool) -> Self {
        let mut heeded = self;
        heeded.stall = self.stall.filter(|_| machine);
        if let Some(WorkMemory::Read { stall, .. }) = &mut heeded.work {
            *stall = stall.filter(|_| work);
        }
        if heeded == self {
            return self;
        }
        let (host, of_work) = heeded.by_side(levels);
        heeded.pressure = of_work.map_or(host, |of_work| host.or(of_work));
        heeded.pressure.safe &= self.work != Some(WorkMemory::Unread);
        heeded
    }

    /// The bytes of RAM in use outside Shoal's work: the machine's less
    /// the work's. None without a reading of the work's.
    pub fn outside_work(&self) -> Option<u64> {
        let Some(WorkMemory::Read {
            in_use: Some(in_use),
            ..
        }) = self.work
        else {
            return None;
        };
        Some(self.memory.used().saturating_sub(in_use))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WorkMemory {
    Read {
        /// Against its limit, which counts what it swapped out.
        memory: Memory,
        /// The bytes of RAM its slice holds in use as the machine's reading
        /// counts them, without page cache, which that counts available, and
        /// whatever its limit; none without the slice, as on macOS.
        in_use: Option<u64>,
        stall: Option<Stall>,
        /// Whether the kernel throttles all of the work at its limit, and
        /// the machine swaps without zram, so what the work holds past the
        /// limit goes to swap rather than RAM.
        throttled: bool,
        flow: Option<Flow>,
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
pub(crate) fn memory(
    levels: &MemoryLevels,
    work: Option<WorkLimit>,
    set_aside: u64,
) -> Result<MemoryReading> {
    let machine = machine(levels)?;
    let Some(work) = work else {
        return Ok(machine);
    };
    Ok(match work.read(set_aside) {
        Ok(read) => MemoryReading {
            work: Some(WorkMemory::Read {
                memory: read.memory,
                in_use: read.in_use,
                stall: read.stall,
                throttled: read.throttled && !swaps_to_zram(),
                flow: read.flow,
            }),
            pressure: (machine.pressure).or(pressure(
                read.memory,
                read.stall,
                levels,
                Measured::Work,
            )),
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

#[cfg(target_os = "linux")]
fn machine(levels: &MemoryLevels) -> Result<MemoryReading> {
    let text = std::fs::read_to_string("/proc/meminfo").context("read memory availability")?;
    let memory = linux_memory(&text)?;
    let stall = read_stall("/proc/pressure/memory".as_ref())?;
    // Neither fails the memory reading: without them, stall alone decides.
    let vmstat = std::fs::read_to_string("/proc/vmstat").ok();
    Ok(MemoryReading {
        memory,
        swap: linux_swap(&text)?,
        stall,
        swap_ins: vmstat.as_deref().and_then(vmstat_swap_ins),
        flow: vmstat.as_deref().and_then(flow::of_machine),
        work: None,
        pressure: pressure(memory, stall, levels, Measured::Machine),
        native: None,
    })
}

/// The machine's RAM in bytes, without swap.
#[cfg(target_os = "linux")]
pub(crate) fn ram() -> Result<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").context("read memory availability")?;
    meminfo_bytes(&text, "MemTotal:")
}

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
pub(crate) fn disk_swap_free() -> Result<u64> {
    pausable_swap(&read_swaps()?)
}

/// The free swap on disk that `/proc/swaps`'s `text` lists for paused
/// commands: none beside a zram device. A scope's swap reading does not
/// tell zram pages from those on disk, and the kernel fills zram first, so
/// a pause there frees no RAM that Shoal could count.
#[cfg(any(target_os = "linux", test))]
fn pausable_swap(text: &str) -> Result<u64> {
    Ok(if lists_zram(text) {
        0
    } else {
        disk_swap_free_in(text)?
    })
}

/// Whether `/proc/swaps`'s `text` lists a zram device.
#[cfg(any(target_os = "linux", test))]
fn lists_zram(text: &str) -> bool {
    text.lines()
        .skip(1)
        .filter_map(|line| line.split_whitespace().next())
        .any(is_zram)
}

/// Whether the machine swaps to zram, which the kernel fills first and
/// which keeps what it swaps in RAM; a failed reading counts as zram.
#[cfg(target_os = "linux")]
fn swaps_to_zram() -> bool {
    read_swaps().map_or(true, |text| lists_zram(&text))
}

/// No slice throttles the work off Linux, so nothing reads this there.
#[cfg(not(target_os = "linux"))]
fn swaps_to_zram() -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn disk_swap_free() -> Result<u64> {
    Ok(0)
}

/// The bytes a pause can push out of RAM now: the free swap on disk on
/// Linux, as [`disk_swap_free`] reads it.
#[cfg(target_os = "linux")]
pub(crate) fn pause_room() -> Result<u64> {
    disk_swap_free()
}

/// The bytes a pause can push out of RAM now: the free space of the volume
/// macOS adds swap files on as it needs them.
#[cfg(target_os = "macos")]
pub(crate) fn pause_room() -> Result<u64> {
    let swap_files = std::path::Path::new("/private/var/vm");
    crate::fsutil::disk_space::available_bytes(swap_files).context("read the swap volume's space")
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn pause_room() -> Result<u64> {
    Ok(0)
}

/// How much swap the machine has, on disk and in zram, which holds its pages
/// in RAM. It says what a pause pushes memory out to, whatever is free of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SwapSizes {
    pub disk: u64,
    pub zram: u64,
}

#[cfg(target_os = "linux")]
pub(crate) fn swap_sizes() -> Result<SwapSizes> {
    swap_sizes_in(&read_swaps()?)
}

/// None on macOS, which adds and removes swap files as it needs them.
#[cfg(not(target_os = "linux"))]
pub(crate) fn swap_sizes() -> Result<SwapSizes> {
    Ok(SwapSizes::default())
}

/// The bytes of swap on disk free now, beside any zram device, which
/// memory running past admission's plan may fill without failing work:
/// none without swap on disk, or off Linux. Zram holds its pages in RAM.
#[cfg(target_os = "linux")]
pub(crate) fn overrun_swap_free() -> Result<u64> {
    disk_swap_free_in(&read_swaps()?)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn overrun_swap_free() -> Result<u64> {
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

/// The pages swapped in since boot, from `/proc/vmstat`.
#[cfg(any(target_os = "linux", test))]
fn vmstat_swap_ins(text: &str) -> Option<u64> {
    text.lines()
        .find_map(|line| line.strip_prefix("pswpin "))?
        .trim()
        .parse()
        .ok()
}

/// The pages swapped in per second between two counts, `previous` and
/// `current`, taken `elapsed` apart.
pub fn swap_in_rate(previous: u64, current: u64, elapsed: std::time::Duration) -> Option<f64> {
    let pages = current.checked_sub(previous)?;
    let seconds = elapsed.as_secs_f64();
    (seconds > 0.0).then(|| pages as f64 / seconds)
}

/// The bytes free on the swap on disk that `/proc/swaps`'s `text` lists,
/// leaving out zram devices, which keep what they swap in RAM.
#[cfg(any(target_os = "linux", test))]
fn disk_swap_free_in(text: &str) -> Result<u64> {
    let on_disk = |device: &SwapDevice| !device.zram;
    total(
        devices_in(text)?
            .iter()
            .filter(|device| on_disk(device))
            .map(|device| device.size - device.used),
    )
}

/// The sizes of the swap that `/proc/swaps`'s `text` lists.
#[cfg(any(target_os = "linux", test))]
fn swap_sizes_in(text: &str) -> Result<SwapSizes> {
    let devices = devices_in(text)?;
    let sizes = |zram| {
        total(
            (devices.iter())
                .filter(|device| device.zram == zram)
                .map(|device| device.size),
        )
    };
    Ok(SwapSizes {
        disk: sizes(false)?,
        zram: sizes(true)?,
    })
}

#[cfg(any(target_os = "linux", test))]
struct SwapDevice {
    zram: bool,
    size: u64,
    used: u64,
}

#[cfg(any(target_os = "linux", test))]
fn devices_in(text: &str) -> Result<Vec<SwapDevice>> {
    let lines = text.lines().skip(1).filter(|line| !line.trim().is_empty());
    lines.map(device_in).collect()
}

#[cfg(any(target_os = "linux", test))]
fn device_in(line: &str) -> Result<SwapDevice> {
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
    Ok(SwapDevice {
        zram: is_zram(name),
        size,
        used,
    })
}

#[cfg(any(target_os = "linux", test))]
fn total(mut bytes: impl Iterator<Item = u64>) -> Result<u64> {
    bytes
        .try_fold(0u64, u64::checked_add)
        .context("swap reading overflow")
}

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

/// The pressure of `memory` and `stall`, `of` whose memory they measure.
fn pressure(
    memory: Memory,
    stall: Option<Stall>,
    levels: &MemoryLevels,
    of: Measured,
) -> MemoryPressure {
    let stalled = |average: fn(&Stall) -> f64, percent: u8| {
        stall.is_some_and(|stall| average(&stall) >= f64::from(percent))
    };
    let stop = levels.stop;
    let in_use = (memory.used_at_least(stop.used_percent)).then(|| PressureReading::InUse {
        of,
        value: percent(memory.used_percent()),
        threshold: stop.used_percent,
    });
    let full_stall =
        (stall.filter(|stall| stall.full_avg10 >= f64::from(stop.stall_percent))).map(|stall| {
            PressureReading::FullStall {
                of,
                value: percent(stall.full_avg10),
                threshold: stop.stall_percent,
            }
        });
    MemoryPressure {
        critical: in_use,
        stalled: full_stall,
        warning: memory.used_at_least(levels.warning.used_percent)
            || stalled(|stall| stall.full_avg10, levels.warning.stall_percent),
        safe: !memory.used_at_least(levels.recovery.used_percent)
            && !stalled(|stall| stall.some_avg60, levels.recovery.stall_percent),
    }
}

/// `value` of a reading as a percent: a share of integers, or a stall that
/// its parser checked lies in 0–100.
fn percent(value: f64) -> Percent {
    Percent::try_from(value).expect("a memory reading is a finite percent")
}

/// macOS's native pressure level alone decides, whatever `levels` say:
/// critical stops at once, and only normal is safe.
#[cfg(target_os = "macos")]
fn machine(_levels: &MemoryLevels) -> Result<MemoryReading> {
    let native = native_pressure()?;
    Ok(MemoryReading {
        memory: native_memory()?,
        swap: None,
        stall: None,
        swap_ins: None,
        flow: None,
        work: None,
        pressure: MemoryPressure {
            critical: (native == Some(NativePressure::Critical))
                .then_some(PressureReading::CriticalLevel),
            stalled: None,
            warning: native.is_some(),
            safe: native.is_none(),
        },
        native,
    })
}

/// The machine's RAM in bytes, without swap.
#[cfg(target_os = "macos")]
pub(crate) fn ram() -> Result<u64> {
    sysctl::read(c"hw.memsize")
}

#[cfg(target_os = "macos")]
fn native_memory() -> Result<Memory> {
    let total: u64 = sysctl::read(c"hw.memsize")?;
    mac_memory(total, kernel_page_size(), page_counts()?)
}

/// The kernel's page size, which counts `host_statistics64`'s pages. A
/// process under Rosetta has pages of 4 KiB beside kernel pages of 16 KiB.
#[cfg(target_os = "macos")]
fn kernel_page_size() -> u64 {
    // libc declares no `vm_kernel_page_size`.
    unsafe extern "C" {
        static vm_kernel_page_size: usize;
    }
    // SAFETY: the kernel sets it before the process starts and never
    // changes it.
    unsafe { vm_kernel_page_size as u64 }
}

/// The pages of `host_statistics64` that hold RAM in use.
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PageCounts {
    /// Anonymous pages in RAM, purgeable ones among them.
    internal: u64,
    purgeable: u64,
    wired: u64,
    occupied_by_compressor: u64,
}

/// Memory in use as Activity Monitor counts it: app memory, which leaves
/// purgeable pages out, wired memory and the compressor's pages.
#[cfg(any(target_os = "macos", test))]
fn mac_memory(total: u64, page_size: u64, pages: PageCounts) -> Result<Memory> {
    let used = (pages.internal.saturating_sub(pages.purgeable))
        .checked_add(pages.wired)
        .and_then(|used| used.checked_add(pages.occupied_by_compressor))
        .and_then(|used| used.checked_mul(page_size))
        .context("memory reading overflow")?;
    ensure!(total > 0, "invalid memory size");
    Ok(Memory {
        total,
        available: total.saturating_sub(used),
    })
}

#[cfg(target_os = "macos")]
fn page_counts() -> Result<PageCounts> {
    let mut info = std::mem::MaybeUninit::<libc::vm_statistics64>::zeroed();
    let mut count = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: the output buffer and count match HOST_VM_INFO64's ABI.
    let result = unsafe {
        libc::host_statistics64(
            super::host::port(),
            libc::HOST_VM_INFO64,
            info.as_mut_ptr().cast(),
            &mut count,
        )
    };
    ensure!(
        result == libc::KERN_SUCCESS,
        "read memory statistics: Mach error {result}"
    );
    let filled = count as usize * std::mem::size_of::<libc::integer_t>();
    let needed = std::mem::offset_of!(
        libc::vm_statistics64,
        total_uncompressed_pages_in_compressor
    );
    ensure!(
        filled >= needed,
        "incomplete memory statistics: {filled} of {needed} bytes"
    );
    // SAFETY: host_statistics64 filled the structure up to `filled`, past
    // every field read here, and zeroed memory holds the rest.
    let info = unsafe { info.assume_init() };
    Ok(PageCounts {
        internal: info.internal_page_count.into(),
        purgeable: info.purgeable_count.into(),
        wired: info.wire_count.into(),
        occupied_by_compressor: info.compressor_page_count.into(),
    })
}

/// macOS's memory pressure level past normal, none where it reads normal.
/// macOS reports 1 normal, 2 warning and 4 critical.
#[cfg(target_os = "macos")]
fn native_pressure() -> Result<Option<NativePressure>> {
    let level: std::ffi::c_int =
        sysctl::read(c"kern.memorystatus_vm_pressure_level").context("read memory pressure")?;
    match level {
        1 => Ok(None),
        2 => Ok(Some(NativePressure::Warning)),
        4 => Ok(Some(NativePressure::Critical)),
        level => anyhow::bail!("unknown memory pressure level {level}"),
    }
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
