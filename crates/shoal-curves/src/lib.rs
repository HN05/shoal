//! What a run Shoal measures used over time, its memory, CPU, concurrency
//! and programs, how a run builds that curve from what it reads while it
//! runs, and what a running run still needs and a waiting one will need
//! over time, as pure code.
//! `docs/design/queue.md`, under Curves, says what a run keeps.
mod curve;
mod fifo;
mod outlook;
mod prediction;
mod profile;
mod programs;
mod recording;

pub use curve::{Curve, MAX_STEPS, Step};
pub use fifo::FifoUse;
pub use outlook::{
    Band, Chance, Demand, Earlier, End, Evidence, Expected, Finish, Follower, HIGH, Learned,
    Lesson, Outlook, Pace, Relation, Timing,
};
pub use prediction::{Forecast, Matcher, Prediction, Rest, waiting_profile};
pub use profile::{PROFILE_STEP, PROFILE_STEPS, Profile};
pub use programs::{MAX_PROGRAM_NAME, MAX_PROGRAMS, MAX_STEP_PROGRAMS, Programs};
pub use recording::{Cpu, CpuCounter, READ_STEP, Reading, Recording};
