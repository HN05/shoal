//! What load protection stops next. `docs/design/protection.md` gives the order
//! and why.
use shoal_ids::{execution_ids::ExecutionId, queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::runs::CommandStop;
use shoal_schedule::stopping::{Stop, Work};

use super::Pressure;
use crate::Agents;
use crate::control::{AgentStop, PROTECTION_CHOICES};
use crate::daemon::Daemon;
use crate::log;
use crate::queue::OneShotStop;

/// What one walk of the stop order came to.
enum Walked {
    Stopped,
    /// An agent picked idle started a turn, so the order is read again.
    Raced,
    Nothing,
}

/// Memory below which stopping a space's work frees too little to be
/// worth its loss.
const NEGLIGIBLE_MEMORY: u64 = 64 << 20;

impl Agents {
    /// Stop work under `pressure`, returning whether anything stopped. An
    /// agent picked idle that started a turn moves in the stop order, so
    /// the order is read again, a few times at most.
    pub async fn stop_for_overload(&self, daemon: &dyn Daemon, pressure: Pressure) -> bool {
        if self.agent_queue.stop_oneshots(OneShotStop::Newest) > 0 {
            log!("{}: stopped a review", pressure.reason());
            return true;
        }
        for _ in 0..PROTECTION_CHOICES {
            match self.stop_first_in_order(daemon, pressure).await {
                Walked::Stopped => return true,
                Walked::Raced => continue,
                Walked::Nothing => return false,
            }
        }
        false
    }

    /// Stop the first entry of the stop order whose stop frees memory.
    async fn stop_first_in_order(&self, daemon: &dyn Daemon, pressure: Pressure) -> Walked {
        let turns = self.protection_turns().await;
        let order = self.stop_order(daemon, &turns).await;
        // An asleep agent's running lease goes before any agent or CI job.
        let mut leases_tried = false;
        // An entry whose stop fails gives way to the next.
        for stop in (order.stops().iter()).filter(|stop| self.frees(daemon, stop)) {
            let lease_first = matches!(stop.work, Work::Job | Work::Agent { .. })
                && !std::mem::replace(&mut leases_tried, true);
            if lease_first && self.stop_asleep_lease_for(daemon, pressure).await {
                self.overload_recovery.reset();
                return Walked::Stopped;
            }
            let stopped = match &stop.work {
                Work::Job => self.stop_job_for(daemon, stop, pressure).await,
                Work::Run(id) => self.stop_run_for(id, pressure),
                Work::Demo(execution) => self.restart_demo_for(daemon, execution, pressure).await,
                // The agent stop starts a new recovery epoch itself.
                Work::Agent { .. } => {
                    let agent = (&order, stop);
                    match self
                        .stop_agent_for_overload(daemon, pressure, agent, &turns)
                        .await
                    {
                        AgentStop::Stopped => return Walked::Stopped,
                        AgentStop::Raced => return Walked::Raced,
                        AgentStop::NotStopped => continue,
                    }
                }
            };
            if stopped {
                self.overload_recovery.reset();
                return Walked::Stopped;
            }
        }
        // With nothing else to stop, an asleep agent's lease may still free
        // some.
        if !leases_tried && self.stop_asleep_lease_for(daemon, pressure).await {
            self.overload_recovery.reset();
            return Walked::Stopped;
        }
        Walked::Nothing
    }

    /// Stop one running lease of an asleep agent for `pressure`, returning
    /// whether one stopped.
    async fn stop_asleep_lease_for(&self, daemon: &dyn Daemon, pressure: Pressure) -> bool {
        let stopped = daemon.leases().stop_a_sleepers_running_lease().await;
        if stopped {
            log!("{}: stopped an asleep agent's lease", pressure.reason());
        }
        stopped
    }

    /// Whether stopping `stop` for its own sake frees memory worth freeing,
    /// by what the queue and the spaces' usage samples say.
    pub fn frees(&self, daemon: &dyn Daemon, stop: &Stop) -> bool {
        frees(
            stop,
            &Sampled {
                agents: self,
                daemon,
            },
        )
    }

    /// End the CI job `stop` names for `pressure`, to rerun once readings
    /// recover, returning whether it did.
    async fn stop_job_for(&self, daemon: &dyn Daemon, stop: &Stop, pressure: Pressure) -> bool {
        let reason = pressure.reason();
        let Some(space) = &stop.space else {
            return false;
        };
        let stopped = daemon
            .job_stops()
            .stop_job_for_overload(space, pressure.load());
        stopped.await.unwrap_or_else(|error| {
            log!("{reason}: CI job of {space} not stopped: {error:#}");
            false
        })
    }

    /// Stop the command or seed build that waited under `id` for
    /// `pressure`, to run again once it fits, returning whether it did.
    fn stop_run_for(&self, id: &QueueEntryId, pressure: Pressure) -> bool {
        let cause = CommandStop::Protection {
            reading: pressure.reading(),
        };
        let stopped = (self.agent_queue).stop_measured(id, cause, pressure.reason());
        if stopped {
            log!("{}: stopped {id}", pressure.reason());
        }
        stopped
    }

    /// Restart the command of the demo `execution` for `pressure`,
    /// returning whether one ran.
    async fn restart_demo_for(
        &self,
        daemon: &dyn Daemon,
        execution: &ExecutionId,
        pressure: Pressure,
    ) -> bool {
        let reason = pressure.reason();
        self.overload_recovery.demo_restarted(execution);
        match daemon.demos().restart_demo_command(execution).await {
            Ok(restarted) => {
                if restarted {
                    log!("{reason}: restarted the command of demo {execution}");
                }
                restarted
            }
            Err(error) => {
                log!("{reason}: demo {execution} not restarted: {error:#}");
                false
            }
        }
    }
}

/// What protection reads of running work to tell whether stopping it
/// frees memory worth freeing.
pub trait Holdings {
    /// The bytes the command or seed build that waited under `id` holds,
    /// none once it runs no more.
    fn run_using(&self, id: &QueueEntryId) -> Option<u64>;

    /// The bytes the processes of `space` hold, none without a sample of
    /// them.
    fn space_using(&self, space: &SpaceId) -> Option<u64>;

    /// Whether protection restarted the demo `execution` since the machine
    /// last recovered.
    fn demo_restarted(&self, execution: &ExecutionId) -> bool;
}

/// Whether stopping `stop` for its own sake frees memory worth freeing, as
/// `holdings` tell: never a light agent's stop, nor that of a command or a
/// space whose processes use negligible memory.
pub fn frees(stop: &Stop, holdings: &impl Holdings) -> bool {
    let worth = |using: Option<u64>| using.is_none_or(|using| using >= NEGLIGIBLE_MEMORY);
    let space_worth =
        || (stop.space.as_ref()).is_none_or(|space| worth(holdings.space_using(space)));
    match &stop.work {
        Work::Job => true,
        Work::Run(id) => (holdings.run_using(id)).is_some_and(|using| using >= NEGLIGIBLE_MEMORY),
        Work::Demo(execution) => !holdings.demo_restarted(execution) && space_worth(),
        Work::Agent { light, .. } => !light && space_worth(),
    }
}

/// What the daemon samples of running work.
struct Sampled<'a> {
    agents: &'a Agents,
    daemon: &'a dyn Daemon,
}

impl Holdings for Sampled<'_> {
    fn run_using(&self, id: &QueueEntryId) -> Option<u64> {
        self.agents.agent_queue.measured_using(id)
    }

    fn space_using(&self, space: &SpaceId) -> Option<u64> {
        let usage = self.daemon.spaces().workspace_usage(space)?;
        Some(usage.memory_bytes)
    }

    fn demo_restarted(&self, execution: &ExecutionId) -> bool {
        self.agents.overload_recovery.restarted_demo(execution)
    }
}

#[cfg(test)]
mod tests;
