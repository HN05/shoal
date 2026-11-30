//! Holding the operating system's sleep inhibitor while agents have work that
//! the `keep_awake` in effect holds the machine for. `docs/design/power.md`
//! says why the inhibitor lasts only as long as a pipe the daemon holds open.
use std::{sync::Arc, time::Duration};

use anyhow::Result;
use rusqlite::Connection;
use shoal_protocol::keep_awake::KeepAwake;
use shoal_store::tree::OwnAgents;
use tokio::sync::watch;

use crate::{
    Agents,
    away::Presence,
    caffeine,
    daemon::{Daemon, Records},
    log,
    state::AgentState,
    turn_state,
};

/// Rechecks without a store change, such as after a failed lookup.
const SWEEP_INTERVAL: Duration = Duration::from_secs(30);
/// Lets a burst of state changes settle into one pass.
const SETTLE: Duration = Duration::from_millis(500);

mod hold;
mod inhibitor;

use hold::{Hold, lost, update};
use inhibitor::INHIBITOR;

pub async fn run(agents: Arc<Agents>, daemon: Arc<dyn Daemon>) {
    let mut changed = agents.store.watch_changes();
    let mut reloaded = agents.config.watch();
    let mut presence = agents.presence();
    let mut machine_sleep = agents.machine_sleep();
    let mut caffeine = caffeine::Following::new(&agents);
    let mut hold = Hold::Released;
    // From here a caffeinate request waits for a pass to apply it.
    agents.applied(None);
    loop {
        let config = agents.config.current();
        let caffeinated = caffeine.current(&agents).await;
        let level = caffeine::in_effect(config.machine.keep_awake, caffeinated);
        let held_for = held_for(level, *presence.borrow_and_update());
        if let Some(wanted) = wanted(&agents, held_for).await {
            let asleep = *machine_sleep.borrow_and_update();
            hold = update(&*daemon, hold, (wanted, asleep), &config, INHIBITOR).await;
            agents.applied(caffeinated);
        }
        let ended = tokio::select! {
            _ = changed.changed() => None,
            _ = reloaded.changed() => None,
            _ = presence.changed() => None,
            _ = machine_sleep.changed() => None,
            () = caffeine.changed(caffeinated) => None,
            error = hold.ended() => Some(error),
            () = tokio::time::sleep(SWEEP_INTERVAL) => None,
        };
        if let Some(error) = ended {
            let asleep = *machine_sleep.borrow();
            hold = lost(&*daemon, error, config, asleep).await;
        }
        tokio::time::sleep(SETTLE).await;
        changed.borrow_and_update();
        reloaded.borrow_and_update();
    }
}

/// The work that holds the machine awake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    /// None does.
    None,
    /// Handing spaces over to other machines, whatever agents do.
    HandingOver,
    /// An agent working on a turn.
    Turns,
    /// An agent working on a turn, or idle while an open PR whose activity
    /// Shoal delivers to it as its next turn is watched.
    TurnsAndWatches,
}

/// The work that holds the machine awake under `level` while the user is
/// where `presence` says.
fn held_for(level: KeepAwake, presence: Presence) -> Work {
    match level {
        KeepAwake::Off => Work::None,
        KeepAwake::Handover if presence.handing_over => Work::HandingOver,
        KeepAwake::Handover => Work::None,
        KeepAwake::Finish if presence.away => Work::Turns,
        KeepAwake::Finish | KeepAwake::On => Work::TurnsAndWatches,
    }
}

/// Whether agents have the work that holds the inhibitor, `held_for`, or
/// `None` when the lookup failed and the current hold should stay.
async fn wanted(agents: &Agents, held_for: Work) -> Option<bool> {
    match held_for {
        Work::None => return Some(false),
        Work::HandingOver => return Some(true),
        Work::Turns | Work::TurnsAndWatches => {}
    }
    match agents.agents_have_work(held_for).await {
        Ok(work) => Some(work),
        Err(error) => {
            log!("keep awake: {error:#}");
            None
        }
    }
}

impl Agents {
    /// Whether agents have the `work` that holds the machine awake.
    pub async fn agents_have_work(&self, work: Work) -> Result<bool> {
        let own = self.own_agents().await?;
        let records = self.records.clone();
        self.store
            .read(move |db| agents_have_work(db, &*records, &own, work))
            .await
    }
}

/// Whether an agent has `work`, the spaces `own` having agents of their own.
fn agents_have_work(
    db: &Connection,
    records: &dyn Records,
    own: &OwnAgents,
    work: Work,
) -> Result<bool> {
    for (id, state) in turn_state::all(db)? {
        let work = match (state, work) {
            (AgentState::Working, _) => true,
            (AgentState::Idle, Work::TurnsAndWatches) => {
                records.links().receives_open_pr_activity(db, &id, own)?
            }
            _ => false,
        };
        if work {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The caffeine generation whose level the keep-awake loop's last pass
/// held the inhibitor for; none while no loop runs.
pub struct Applied(pub(crate) watch::Sender<Option<Applying>>);

impl Default for Applied {
    fn default() -> Self {
        Self(watch::Sender::new(None))
    }
}

/// What a pass of the keep-awake loop applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Applying {
    /// The caffeine that stood; none under the config's level.
    pub(crate) generation: Option<u64>,
}

impl Agents {
    /// A pass of the keep-awake loop held the inhibitor as `standing` asks.
    fn applied(&self, standing: Option<caffeine::Standing>) {
        let generation = standing.map(caffeine::Standing::generation);
        self.applied.0.send_replace(Some(Applying { generation }));
    }

    /// Wait until the keep-awake loop, where one runs, applied the caffeine
    /// `generation` or a later one, or that caffeine no longer stands.
    pub(crate) async fn caffeine_applied(&self, generation: u64) {
        let mut applied = self.applied.0.subscribe();
        // The sender lives as long as `self`, so the wait cannot fail.
        let _ = (applied.wait_for(|applied| match applied {
            None => true,
            Some(applying) => {
                applying.generation >= Some(generation) || !self.caffeine_stands(generation)
            }
        }))
        .await;
    }
}

#[cfg(test)]
mod tests;
