//! Native machine load readings. Unavailable or malformed readings are errors,
//! never evidence that an agent should be stopped.
mod cpu;
#[cfg(target_os = "macos")]
mod host;
mod memory;

pub use cpu::{CpuTicks, cpu_ticks};
pub(crate) use memory::MemoryLevel;
pub use memory::{
    Memory, MemoryLevels, MemoryPressure, MemoryReading, SampledWork, Stall, WorkLimit, WorkMemory,
    disk_swap_free, memory, overrun_swap_free, pause_room, ram, swap_in_rate,
};
