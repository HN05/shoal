//! What a run Shoal measures used over time, its memory, CPU, concurrency
//! and programs, and how a run builds that curve from what it reads while
//! it runs, as pure code.
//! `docs/design/queue.md`, under Curves, says what a run keeps.
mod curve;
mod programs;
mod recording;

pub use curve::{Curve, MAX_STEPS, Step};
pub use programs::{MAX_PROGRAM_NAME, MAX_PROGRAMS, MAX_STEP_PROGRAMS, Programs};
pub use recording::{Cpu, CpuCounter, READ_STEP, Reading, Recording};
