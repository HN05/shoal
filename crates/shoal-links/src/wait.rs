pub mod activity;
pub mod background;
pub mod branch_report;
pub mod changes;
pub mod conflict_cancels;
pub mod cursor;
mod cursor_guards;
pub mod delivery;
pub mod elsewhere;
pub mod followed;
pub mod framing;
pub mod merge_lookups;
mod merge_runs;
pub mod poll;
pub mod pr_ends;
pub mod reads;
pub(crate) mod records;
pub mod selection;
pub mod sharing;
pub mod start;
pub mod starts;
mod synced;
mod trial_merges;
mod turns;
mod waits;
pub mod wake_log;

pub use waits::{ActiveWait, ActiveWaits};

/// Route each change to the updates queued for a space's agent to what `D`
/// finds depending on that space.
pub fn pending_dependents<D: shoal_store::watches::SpaceDependents>()
-> shoal_store::watches::Interest {
    shoal_store::watches::Interest::space_dependents::<records::PendingKind, D>()
}

use shoal_protocol::{alerts::Alert, links::Updates};

pub trait UpdatesExt {
    fn superseded() -> Self;

    fn timed_out() -> Self;

    fn messages(messages: Vec<Alert>) -> Self;
}

impl UpdatesExt for Updates {
    fn superseded() -> Self {
        Self {
            updates: Vec::new(),
            alerts: Vec::new(),
            leftovers: Vec::new(),
            own_memory_rise: None,
            timed_out: false,
            superseded: true,
        }
    }

    fn timed_out() -> Self {
        Self {
            updates: Vec::new(),
            alerts: Vec::new(),
            leftovers: Vec::new(),
            own_memory_rise: None,
            timed_out: true,
            superseded: false,
        }
    }

    fn messages(messages: Vec<Alert>) -> Self {
        Self {
            updates: Vec::new(),
            alerts: messages,
            leftovers: Vec::new(),
            own_memory_rise: None,
            timed_out: false,
            superseded: false,
        }
    }
}
