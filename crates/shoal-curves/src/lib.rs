//! The memory and CPU a run Shoal measures used over time, and how a run
//! builds its curve from what it reads while it runs, as pure code.
//! `docs/design/queue.md`, under Curves, says what a run keeps.
mod curve;
mod recording;

pub use curve::{Curve, MAX_STEPS, Step};
pub use recording::{Cpu, CpuCounter, READ_STEP, Reading, Recording};
