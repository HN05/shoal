//! The order the agent queue starts and stops work in, how it answers a
//! memory overrun, and where a hub places a new space. Each policy reads only
//! the snapshot its caller builds, never the daemon's or the hub's state.

pub mod dependencies;
pub mod exclusive;
pub mod feedback;
pub mod headroom;
pub mod overlap;
pub mod overrun;
pub mod placement;
pub mod plan;
pub mod pressure;
pub mod ranking;
pub mod relief;
pub mod run_order;
pub mod scheduler;
pub mod snapshot;
pub mod stopping;
pub mod warmth;
