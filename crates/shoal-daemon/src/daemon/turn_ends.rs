//! Acting on spaces once their agents' turns end: one loop carries out
//! what Shoal recorded to happen only between turns.
use std::{collections::HashSet, sync::Arc, time::Duration};

use shoal_ids::space_ids::SpaceId;

use crate::daemon::{Manager, log};
use relocations::Relocations;

mod relocations;

/// How often the spaces are looked at besides when an agent's state
/// changes, for what changes without it, such as a workspace whose setup
/// finished.
const RECHECK: Duration = Duration::from_secs(5);

/// Act on each space whose agent's turn ended, as long as the daemon runs.
pub(crate) async fn run(manager: Arc<Manager>) {
    let mut agents = manager.signals.watch_agents();
    let mut relocations = Relocations::default();
    loop {
        manager.start_relocations(&mut relocations);
        manager.act_beside(&relocations).await;
        loop {
            tokio::select! {
                _ = agents.changed() => break,
                () = tokio::time::sleep(RECHECK) => break,
                again = relocations.ended() => {
                    // What waited for this conversion goes first, so that one
                    // asked for over and over never holds it back.
                    manager.act_beside(&relocations).await;
                    relocations.start(&manager, again.into_iter().collect());
                }
            }
        }
    }
}

impl Manager {
    fn start_relocations(self: &Arc<Self>, relocations: &mut Relocations) {
        match self.spaces.converting_spaces() {
            Ok(converting) => relocations.start(self, converting),
            Err(error) => log!("conversions: {error:#}"),
        }
    }

    async fn act_beside(self: &Arc<Self>, relocations: &Relocations) {
        let converting = relocations.spaces();
        let acted = self.act_on_turn_ends(&converting);
        self.slow_record.pass("turn ends", acted).await;
    }

    /// Do what waits for the end of an agent's turn, for each space whose
    /// agent's turn ended but those of `converting`, whose conversions may
    /// replace their agents now.
    async fn act_on_turn_ends(self: &Arc<Self>, converting: &HashSet<SpaceId>) {
        let daemon: Arc<dyn shoal_agents::daemon::Daemon> = self.clone();
        let restarted = self.agents.restart_finished_turns(&daemon, converting);
        if let Err(error) = restarted.await {
            log!("restarts: {error:#}");
        }
        let moved = self.spaces.start_moves_after_turns(&**self, converting);
        if let Err(error) = moved.await {
            log!("moves after turns: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests;
