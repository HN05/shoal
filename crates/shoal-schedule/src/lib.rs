//! The order the agent queue starts and stops work in, how it answers a
//! memory overrun, and the machine a hub places a new space on. Each policy
//! reads only the snapshot its caller builds, never the daemon's or the
//! hub's state.

pub mod overrun;
pub mod placement;
pub mod ranking;
pub mod run_order;
pub mod scheduler;
pub mod snapshot;
pub mod stopping;
