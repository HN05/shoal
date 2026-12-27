use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::process::load::{MemoryLevel, MemoryLevels};

shoal_states::states! {
    #[derive(Default)]
    Load {
        Light => "light",
        #[default]
        Balanced => "balanced",
        Full => "full",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Levels {
    warning: u8,
    stop: u8,
    recovery: u8,
}

impl Levels {
    const fn new(warning: u8, stop: u8, recovery: u8) -> Self {
        Self {
            warning,
            stop,
            recovery,
        }
    }
}

impl Load {
    /// Whether free swap on disk may hold admission's reserve for
    /// mispredictions: on a machine the user sits at, Shoal's work never
    /// goes to swap by plan.
    pub(super) fn swap_covers_reserve(self) -> bool {
        self != Self::Light
    }

    /// Whether admission may plan work past the memory free below the
    /// warning threshold, within the overrun margin: only on a machine that
    /// runs nothing but Shoal's work.
    pub(super) fn plans_overruns(self) -> bool {
        self == Self::Full
    }

    /// The share of the free swap on disk, in percent, that memory may run
    /// past admission's plan by, and for how long, before the overrun
    /// hurts: none on a machine the user sits at, a misprediction now and
    /// then on a shared one, and the whole of it on a dedicated one.
    fn overrun(self) -> (u8, Duration) {
        match self {
            Self::Light => (0, Duration::ZERO),
            Self::Balanced => (50, Duration::from_secs(2 * 60)),
            Self::Full => (100, Duration::from_secs(10 * 60)),
        }
    }

    /// The share of busy CPU time, in percent, past which agents hear of it
    /// and a CI job beside running ones waits.
    fn cpu_warning(self) -> u8 {
        match self {
            Self::Light => 60,
            Self::Balanced => 80,
            Self::Full => 95,
        }
    }

    /// The share of RAM in use. Only Linux reads these; macOS uses native
    /// pressure.
    fn memory(self) -> Levels {
        match self {
            Self::Light => Levels::new(75, 90, 70),
            Self::Balanced => Levels::new(85, 95, 80),
            Self::Full => Levels::new(95, 98, 90),
        }
    }

    /// The share of RAM, in percent, `memory_limit` defaults to on Linux.
    /// It leaves room for zram, whose compressed pages RAM holds outside
    /// the work slice.
    pub(super) fn work_memory_percent(self) -> u8 {
        match self {
            Self::Light => 60,
            Self::Balanced => 75,
            Self::Full => 85,
        }
    }

    /// The share of time tasks stall waiting for memory, as Linux's pressure
    /// stall information reports it: every task over ten seconds warns and
    /// stops, and recovery waits for some tasks over a minute. Every task
    /// stalling is throughput lost, so no level lets it rise far: a thrashing
    /// machine finishes less work, whatever else it runs.
    fn memory_stall(self) -> Levels {
        match self {
            Self::Light => Levels::new(1, 3, 1),
            Self::Balanced => Levels::new(3, 7, 1),
            Self::Full => Levels::new(5, 10, 2),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Overload {
    pub memory: Memory,
    pub cpu: Cpu,
    pub disk: Disk,
    pub recovery: Recovery,
    pub warning: Warning,
    pub cooldown_seconds: u64,
    pub poll_seconds: u64,
}

impl Default for Overload {
    fn default() -> Self {
        Self {
            memory: Memory::default(),
            cpu: Cpu::default(),
            disk: Disk::default(),
            recovery: Recovery::default(),
            warning: Warning::default(),
            cooldown_seconds: 5,
            poll_seconds: 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Memory {
    pub enabled: bool,
    pub used_percent: u8,
    pub stall_percent: u8,
    pub sustained_seconds: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overrun_gib: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overrun_minutes: Option<u64>,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            enabled: true,
            used_percent: Load::default().memory().stop,
            stall_percent: Load::default().memory_stall().stop,
            sustained_seconds: 10,
            overrun_gib: None,
            overrun_minutes: None,
        }
    }
}

/// How far memory may run past admission's plan, and for how long, before
/// the overrun hurts the machine's work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverrunMargin {
    pub bytes: u64,
    pub lasts: Duration,
    /// Whether an overrun may outlast it while sharing memory through swap
    /// gets more of the work done.
    pub extends_while_it_helps: bool,
}

impl Memory {
    /// The margin under `load` where `swap_free` bytes of swap on disk are
    /// free, as far as the settings leave it to `load`.
    pub(super) fn overrun_margin(&self, load: Load, swap_free: u64) -> OverrunMargin {
        let (percent, lasts) = load.overrun();
        let share = u128::from(swap_free) * u128::from(percent) / 100;
        OverrunMargin {
            bytes: (self.overrun_gib)
                .map_or(u64::try_from(share).unwrap_or(u64::MAX), |gib| gib << 30),
            lasts: (self.overrun_minutes)
                .map_or(lasts, |minutes| Duration::from_secs(minutes * 60)),
            extends_while_it_helps: load == Load::Full && self.overrun_minutes.is_none(),
        }
    }
}

/// CPU warnings, which stop nothing: CPU time is a soft resource.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cpu {
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Disk {
    pub enabled: bool,
    pub reset_free_gib: u64,
    pub cleanup_free_gib: u64,
    pub stop_free_gib: u64,
}

impl Default for Disk {
    fn default() -> Self {
        Self {
            enabled: true,
            reset_free_gib: 48,
            cleanup_free_gib: 5,
            stop_free_gib: 2,
        }
    }
}

impl Disk {
    pub fn reset_free_bytes(&self) -> u64 {
        self.reset_free_gib << 30
    }

    pub fn cleanup_free_bytes(&self) -> u64 {
        self.cleanup_free_gib << 30
    }

    pub fn stop_free_bytes(&self) -> u64 {
        self.stop_free_gib << 30
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Recovery {
    pub enabled: bool,
    pub memory_used_percent: u8,
    pub memory_stall_percent: u8,
    pub sustained_seconds: u64,
}

impl Default for Recovery {
    fn default() -> Self {
        Self {
            enabled: true,
            memory_used_percent: Load::default().memory().recovery,
            memory_stall_percent: Load::default().memory_stall().recovery,
            sustained_seconds: 60,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Warning {
    pub enabled: bool,
    pub memory_used_percent: u8,
    pub memory_stall_percent: u8,
    pub cpu_used_percent: u8,
    pub cpu_sustained_seconds: u64,
    pub(crate) disk_free_gib: u64,
    pub repeat_minutes: u64,
}

impl Default for Warning {
    fn default() -> Self {
        Self {
            enabled: true,
            memory_used_percent: Load::default().memory().warning,
            memory_stall_percent: Load::default().memory_stall().warning,
            cpu_used_percent: Load::default().cpu_warning(),
            cpu_sustained_seconds: 60,
            disk_free_gib: 32,
            repeat_minutes: 30,
        }
    }
}

impl Warning {
    pub fn disk_free_bytes(&self) -> u64 {
        self.disk_free_gib << 30
    }
}

impl Overload {
    pub fn memory_levels(&self) -> MemoryLevels {
        MemoryLevels {
            stop: MemoryLevel {
                used_percent: self.memory.used_percent,
                stall_percent: self.memory.stall_percent,
            },
            warning: MemoryLevel {
                used_percent: self.warning.memory_used_percent,
                stall_percent: self.warning.memory_stall_percent,
            },
            recovery: MemoryLevel {
                used_percent: self.recovery.memory_used_percent,
                stall_percent: self.recovery.memory_stall_percent,
            },
        }
    }

    /// Set the memory thresholds and CPU warning level `written`, the
    /// `[machine.overload]` table as the file spells it, leaves out from
    /// `load`.
    pub(crate) fn follow_load(&mut self, load: Load, written: &toml::Table) {
        let unset = |table: &str, key: &str| {
            written
                .get(table)
                .and_then(toml::Value::as_table)
                .is_none_or(|table| !table.contains_key(key))
        };
        let (memory, stall) = (load.memory(), load.memory_stall());
        for (table, key, value, level) in [
            (
                "memory",
                "used_percent",
                &mut self.memory.used_percent,
                memory.stop,
            ),
            (
                "memory",
                "stall_percent",
                &mut self.memory.stall_percent,
                stall.stop,
            ),
            (
                "warning",
                "memory_used_percent",
                &mut self.warning.memory_used_percent,
                memory.warning,
            ),
            (
                "warning",
                "memory_stall_percent",
                &mut self.warning.memory_stall_percent,
                stall.warning,
            ),
            (
                "warning",
                "cpu_used_percent",
                &mut self.warning.cpu_used_percent,
                load.cpu_warning(),
            ),
            (
                "recovery",
                "memory_used_percent",
                &mut self.recovery.memory_used_percent,
                memory.recovery,
            ),
            (
                "recovery",
                "memory_stall_percent",
                &mut self.recovery.memory_stall_percent,
                stall.recovery,
            ),
        ] {
            if unset(table, key) {
                *value = level;
            }
        }
    }

    pub(crate) fn validate(&self) -> Result<()> {
        crate::config_error::ensure(
            "machine.overload.memory.used_percent",
            (50..=99).contains(&self.memory.used_percent),
            format_args!("machine.overload.memory.used_percent must be between 50 and 99"),
        )?;
        crate::config_error::ensure(
            "machine.overload.memory.stall_percent",
            (1..=99).contains(&self.memory.stall_percent),
            format_args!("machine.overload.memory.stall_percent must be between 1 and 99"),
        )?;
        crate::config_error::ensure(
            "machine.overload.memory.sustained_seconds",
            self.memory.sustained_seconds <= 86400,
            format_args!("machine.overload.memory.sustained_seconds must be between 0 and 86400"),
        )?;
        crate::config_error::ensure(
            "machine.overload.memory.overrun_gib",
            self.memory
                .overrun_gib
                .is_none_or(|gib| gib <= MAX_FREE_GIB),
            format_args!(
                "machine.overload.memory.overrun_gib must be between 0 and {MAX_FREE_GIB}"
            ),
        )?;
        crate::config_error::ensure(
            "machine.overload.memory.overrun_minutes",
            self.memory
                .overrun_minutes
                .is_none_or(|minutes| minutes <= 1440),
            format_args!("machine.overload.memory.overrun_minutes must be between 0 and 1440"),
        )?;
        crate::config_error::ensure_combination(
            &[
                &["machine", "overload", "recovery", "memory_used_percent"],
                &["machine", "overload", "memory", "used_percent"],
            ],
            self.recovery.memory_used_percent > 0
                && self.recovery.memory_used_percent < self.memory.used_percent,
            format_args!(
                "machine.overload.recovery.memory_used_percent must be positive and below machine.overload.memory.used_percent"
            ),
        )?;
        crate::config_error::ensure_combination(
            &[
                &["machine", "overload", "recovery", "memory_stall_percent"],
                &["machine", "overload", "memory", "stall_percent"],
            ],
            self.recovery.memory_stall_percent > 0
                && self.recovery.memory_stall_percent < self.memory.stall_percent,
            format_args!(
                "machine.overload.recovery.memory_stall_percent must be positive and below machine.overload.memory.stall_percent"
            ),
        )?;
        crate::config_error::ensure(
            "machine.overload.disk.stop_free_gib",
            (1..=MAX_FREE_GIB).contains(&self.disk.stop_free_gib),
            format_args!(
                "machine.overload.disk.stop_free_gib must be between 1 and {MAX_FREE_GIB}"
            ),
        )?;
        crate::config_error::ensure_combination(
            &[
                &["machine", "overload", "disk", "cleanup_free_gib"],
                &["machine", "overload", "disk", "stop_free_gib"],
            ],
            (self.disk.stop_free_gib..=MAX_FREE_GIB).contains(&self.disk.cleanup_free_gib),
            format_args!(
                "machine.overload.disk.cleanup_free_gib must be between machine.overload.disk.stop_free_gib and {MAX_FREE_GIB}"
            ),
        )?;
        crate::config_error::ensure_combination(
            &[
                &["machine", "overload", "disk", "reset_free_gib"],
                &["machine", "overload", "disk", "cleanup_free_gib"],
            ],
            (self.disk.cleanup_free_gib..=MAX_FREE_GIB).contains(&self.disk.reset_free_gib),
            format_args!(
                "machine.overload.disk.reset_free_gib must be between machine.overload.disk.cleanup_free_gib and {MAX_FREE_GIB}"
            ),
        )?;
        validate_seconds(
            self.recovery.sustained_seconds,
            "machine.overload.recovery.sustained_seconds",
        )?;
        crate::config_error::ensure(
            "machine.overload.warning.memory_used_percent",
            (1..=99).contains(&self.warning.memory_used_percent),
            format_args!("machine.overload.warning.memory_used_percent must be between 1 and 99"),
        )?;
        crate::config_error::ensure_combination(
            &[
                &["machine", "overload", "warning", "memory_stall_percent"],
                &["machine", "overload", "memory", "stall_percent"],
            ],
            (1..=self.memory.stall_percent).contains(&self.warning.memory_stall_percent),
            format_args!(
                "machine.overload.warning.memory_stall_percent must be between 1 and machine.overload.memory.stall_percent"
            ),
        )?;
        crate::config_error::ensure(
            "machine.overload.warning.cpu_used_percent",
            (1..=100).contains(&self.warning.cpu_used_percent),
            format_args!("machine.overload.warning.cpu_used_percent must be between 1 and 100"),
        )?;
        validate_seconds(
            self.warning.cpu_sustained_seconds,
            "machine.overload.warning.cpu_sustained_seconds",
        )?;
        crate::config_error::ensure(
            "machine.overload.warning.disk_free_gib",
            (1..=MAX_FREE_GIB).contains(&self.warning.disk_free_gib),
            format_args!(
                "machine.overload.warning.disk_free_gib must be between 1 and {MAX_FREE_GIB}"
            ),
        )?;
        crate::config_error::ensure(
            "machine.overload.warning.repeat_minutes",
            (1..=1440).contains(&self.warning.repeat_minutes),
            format_args!("machine.overload.warning.repeat_minutes must be between 1 and 1440"),
        )?;
        validate_seconds(self.poll_seconds, "machine.overload.poll_seconds")?;
        validate_seconds(self.cooldown_seconds, "machine.overload.cooldown_seconds")
    }
}

/// One PiB keeps byte thresholds far from overflow.
const MAX_FREE_GIB: u64 = 1 << 20;

fn validate_seconds(value: u64, key: &str) -> Result<()> {
    crate::config_error::ensure(
        key,
        (1..=86400).contains(&value),
        format_args!("{key} must be between 1 and 86400"),
    )
}

#[cfg(test)]
mod tests;
