//! The machine a hub places a new space on. `docs/design/hub.md` says what
//! placement decides and what it leaves to each machine's queue.
use fitting::Fits;
use shoal_protocol::placement::{Placed, Placement, Reason, Skipped, snapshot::Snapshot};

mod balanced;
pub mod fitting;
mod open_modes;
pub mod pool;
pub mod speeds;

pub use balanced::Balanced;
pub use open_modes::open_modes;

pub trait Placer {
    fn place(&self, snapshot: &Snapshot) -> Placement;
}

/// The `local` policy: every start stays on the caller's machine, unless
/// the snapshot lists that machine as unable to take it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Local;

impl Placer for Local {
    fn place(&self, snapshot: &Snapshot) -> Placement {
        let caller = &snapshot.request.caller;
        let listed = (snapshot.machines.iter()).find(|machine| &machine.id == caller);
        if let Some(why) = listed.and_then(|machine| snapshot.request.unfit(machine)) {
            return Placement {
                ranked: Vec::new(),
                skipped: vec![Skipped {
                    machine: caller.clone(),
                    why,
                }],
            };
        }
        Placement {
            ranked: vec![Placed {
                machine: caller.clone(),
                reason: Reason::Local,
            }],
            skipped: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests;
