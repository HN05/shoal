//! Native machine load readings. Unavailable or malformed readings are errors,
//! never evidence that an agent should be stopped. The daemon takes them through
//! [`crate::host_readings::HostReadings`].
mod cpu;
#[cfg(target_os = "macos")]
mod host;
mod memory;

pub use cpu::CpuTicks;
pub(crate) use cpu::cpu_ticks;
pub use memory::{
    Flow, Memory, MemoryLevels, MemoryPressure, MemoryReading, SampledWork, Stall, SwapSizes,
    WorkLimit, WorkMemory, swap_in_rate,
};
pub(crate) use memory::{
    MemoryLevel, disk_swap_free, memory, overrun_swap_free, pause_room, ram, swap_sizes,
};
