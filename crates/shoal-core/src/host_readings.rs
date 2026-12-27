//! What a daemon reads of the machine it runs on: its memory, load, disk
//! space, power and container engines. `docs/design/daemon.md` says why a
//! test daemon reads none of it.
use std::{
    io,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Instant,
};

use anyhow::Result;
use shoal_protocol::env::{Environment, TEST_FIXED_HOST};

use crate::process::load::{
    self, CpuTicks, Memory, MemoryLevels, MemoryPressure, MemoryReading, SwapSizes, WorkLimit,
};

/// The source of the daemon's readings, whose clones share it. Each reading
/// says what a fixed host answers, so a new one cannot leave tests out.
#[derive(Debug, Clone)]
pub struct HostReadings(Source);

#[derive(Debug, Clone)]
enum Source {
    Machine,
    Fixed(Arc<FixedHost>),
}

/// A host with ample memory and disk space, idle cores, mains power, its
/// user present and no container engine.
#[derive(Debug)]
struct FixedHost {
    free_bytes: AtomicU64,
    total_memory: AtomicU64,
    available_memory: AtomicU64,
    pause_room: AtomicU64,
    lags: AtomicBool,
    started: Instant,
}

impl FixedHost {
    /// Above every default threshold, and below what a test can configure.
    const FREE_BYTES: u64 = 64 << 30;
    const MEMORY: Memory = Memory {
        total: 1 << 50,
        available: 1 << 50,
    };

    fn new() -> Self {
        Self {
            free_bytes: AtomicU64::new(Self::FREE_BYTES),
            total_memory: AtomicU64::new(Self::MEMORY.total),
            available_memory: AtomicU64::new(Self::MEMORY.available),
            pause_room: AtomicU64::new(0),
            lags: AtomicBool::new(false),
            started: Instant::now(),
        }
    }

    fn memory(&self) -> MemoryReading {
        MemoryReading {
            memory: Memory {
                total: self.total_memory.load(Ordering::SeqCst),
                available: self.available_memory.load(Ordering::SeqCst),
            },
            swap: None,
            stall: None,
            swap_ins: None,
            flow: None,
            work: None,
            pressure: MemoryPressure {
                critical: None,
                stalled: None,
                warning: false,
                safe: true,
            },
            native: None,
        }
    }

    /// The ticks pass, since a reading without any says nothing of the load.
    fn idle_ticks(&self) -> CpuTicks {
        CpuTicks {
            total: u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
            ..CpuTicks::default()
        }
    }
}

impl HostReadings {
    /// What a daemon that inherited `inherited` reads. Only a `debug` build
    /// heeds [`TEST_FIXED_HOST`].
    pub fn inherited(inherited: &Environment, debug: bool) -> Self {
        Self(match debug && inherited.is_set(TEST_FIXED_HOST) {
            true => Source::Fixed(Arc::new(FixedHost::new())),
            false => Source::Machine,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fixed() -> Self {
        Self(Source::Fixed(Arc::new(FixedHost::new())))
    }

    /// Read `free` bytes as every filesystem's free space from now on.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_free_bytes(&self, free: u64) {
        match &self.0 {
            Source::Machine => panic!("the machine decides its free space"),
            Source::Fixed(host) => host.free_bytes.store(free, Ordering::SeqCst),
        }
    }

    /// Read `memory` as the machine's from now on, which stays safe and
    /// under no pressure.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_memory(&self, memory: Memory) {
        let host = self.fixed_host("the machine decides its memory");
        host.total_memory.store(memory.total, Ordering::SeqCst);
        host.available_memory
            .store(memory.available, Ordering::SeqCst);
    }

    /// Let paused commands push `room` bytes out of RAM from now on.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_pause_room(&self, room: u64) {
        let host = self.fixed_host("the machine decides its swap");
        host.pause_room.store(room, Ordering::SeqCst);
    }

    #[cfg(any(test, feature = "test-support"))]
    fn fixed_host(&self, machine: &str) -> &FixedHost {
        match &self.0 {
            Source::Machine => panic!("{machine}"),
            Source::Fixed(host) => host,
        }
    }

    /// Read memory as a machine does, which shows a start's only later.
    #[cfg(any(test, feature = "test-support"))]
    pub fn lag_behind_starts(&self) {
        match &self.0 {
            Source::Machine => panic!("the machine lags already"),
            Source::Fixed(host) => host.lags.store(true, Ordering::SeqCst),
        }
    }

    /// Whether the memory reading shows a start's memory only later, so that
    /// the next start waits for it. A fixed host's never shows any.
    pub fn lags_behind_starts(&self) -> bool {
        match &self.0 {
            Source::Machine => true,
            Source::Fixed(host) => host.lags.load(Ordering::SeqCst),
        }
    }

    /// Whether the daemon follows the machine, so that it may also hold it
    /// awake and cap its work there.
    pub fn follows_machine(&self) -> bool {
        matches!(self.0, Source::Machine)
    }

    /// What `machine` reads, or `fixed` on a fixed host, for a reading
    /// another crate makes.
    pub fn read<T>(&self, machine: impl FnOnce() -> T, fixed: T) -> T {
        match self.0 {
            Source::Machine => machine(),
            Source::Fixed(_) => fixed,
        }
    }

    /// The memory in use against `levels`, with that of Shoal's work against
    /// its limit, as [`load::memory`] reads both.
    pub fn memory(
        &self,
        levels: &MemoryLevels,
        work: Option<WorkLimit>,
        set_aside: u64,
    ) -> Result<MemoryReading> {
        match &self.0 {
            Source::Machine => load::memory(levels, work, set_aside),
            Source::Fixed(host) => Ok(host.memory()),
        }
    }

    /// The bytes of RAM, without swap.
    pub fn ram(&self) -> Result<u64> {
        match &self.0 {
            Source::Machine => load::ram(),
            Source::Fixed(host) => Ok(host.total_memory.load(Ordering::SeqCst)),
        }
    }

    /// The free swap on disk, which may hold admission's reserve for
    /// mispredictions: none beside a zram device, or where it cannot be
    /// read.
    pub fn disk_swap_free(&self) -> u64 {
        self.read(|| load::disk_swap_free().unwrap_or(0), 0)
    }

    /// The bytes a pause can push a command's memory out of RAM to: the
    /// free swap on disk, or on macOS the free space of its swap volume;
    /// none where it cannot be read.
    pub fn pause_room(&self) -> u64 {
        match &self.0 {
            Source::Machine => load::pause_room().unwrap_or(0),
            Source::Fixed(host) => host.pause_room.load(Ordering::SeqCst),
        }
    }

    /// The swap the machine has, whatever is free of it.
    pub fn swap_sizes(&self) -> Result<SwapSizes> {
        self.read(load::swap_sizes, Ok(SwapSizes::default()))
    }

    /// The bytes of swap on disk that memory running past admission's plan
    /// may fill.
    pub fn overrun_swap_free(&self) -> Result<u64> {
        self.read(load::overrun_swap_free, Ok(0))
    }

    pub fn cpu_ticks(&self) -> Result<CpuTicks> {
        match &self.0 {
            Source::Machine => load::cpu_ticks(),
            Source::Fixed(host) => Ok(host.idle_ticks()),
        }
    }

    /// The free space of the filesystem that holds `path`.
    pub fn available_bytes(&self, path: &Path) -> io::Result<u64> {
        match &self.0 {
            Source::Machine => crate::fsutil::disk_space::available_bytes(path),
            Source::Fixed(host) => Ok(host.free_bytes.load(Ordering::SeqCst)),
        }
    }
}

#[cfg(test)]
mod tests;
