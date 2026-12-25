use shoal_ids::{execution_ids::ExecutionId, queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::{pressure::PressureReading, runs::CommandStop};
use shoal_schedule::{
    overrun::{self, Overrun, Response},
    stopping::{Stop, Work},
};

use super::{Pressed, Pressure};
use crate::Agents;
use crate::control::{AgentStop, PROTECTION_CHOICES};
use crate::daemon::Daemon;
use crate::log;
use crate::queue::OneShotStop;

enum Walked {
    Stopped,
    Raced,
    Nothing,
}

const NEGLIGIBLE_MEMORY: u64 = 64 << 20;

impl Agents {
    pub async fn stop_for_overload(&self, daemon: &dyn Daemon, pressure: Pressure) -> bool {
        (self.stop_for_overrun(daemon, pressure, Pressed::default())).await
    }

    /// An agent picked idle that started a turn moves in the stop order, so the
    /// order is read again, a few times at most.
    pub async fn stop_for_overrun(
        &self,
        daemon: &dyn Daemon,
        pressure: Pressure,
        pressed: Pressed,
    ) -> bool {
        if self.agent_queue.stop_oneshots(OneShotStop::Newest) > 0 {
            log!("{}: stopped a review", pressure.reason());
            return true;
        }
        for _ in 0..PROTECTION_CHOICES {
            match self.stop_first_in_order(daemon, pressure, pressed).await {
                Walked::Stopped => return true,
                Walked::Raced => continue,
                Walked::Nothing => return false,
            }
        }
        false
    }

    /// Of the commands and seed builds of one band that follow one another in
    /// the order, the overrun decision picks which to pause or stop.
    async fn stop_first_in_order(
        &self,
        daemon: &dyn Daemon,
        pressure: Pressure,
        pressed: Pressed,
    ) -> Walked {
        let turns = self.protection_turns().await;
        let order = self.stop_order(daemon, &turns).await;
        let freeing: Vec<&Stop> = (order.stops().iter())
            .filter(|stop| self.frees(daemon, stop))
            .collect();
        let mut leases_tried = false;
        let mut next = 0;
        while let Some(stop) = freeing.get(next).copied() {
            next += 1;
            let lease_first = matches!(stop.work, Work::Job | Work::Agent { .. })
                && !std::mem::replace(&mut leases_tried, true);
            if lease_first && self.stop_asleep_lease_for(daemon, pressure).await {
                self.overload_recovery.reset();
                return Walked::Stopped;
            }
            let stopped = match &stop.work {
                Work::Job => self.stop_job_for(daemon, stop, pressure).await,
                Work::Run(id) if pressed.over == 0 => self.stop_run_for(id, pressure),
                Work::Run(_) => {
                    let runs = runs_in_turn(&freeing[next - 1..]);
                    next += runs.len() - 1;
                    self.answer_with_runs(runs, pressure, pressed)
                }
                Work::Demo(execution) => self.restart_demo_for(daemon, execution, pressure).await,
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
        if !leases_tried && self.stop_asleep_lease_for(daemon, pressure).await {
            self.overload_recovery.reset();
            return Walked::Stopped;
        }
        Walked::Nothing
    }

    async fn stop_asleep_lease_for(&self, daemon: &dyn Daemon, pressure: Pressure) -> bool {
        let stopped = daemon.leases().stop_a_sleepers_running_lease().await;
        if stopped {
            log!("{}: stopped an asleep agent's lease", pressure.reason());
        }
        stopped
    }

    pub fn frees(&self, daemon: &dyn Daemon, stop: &Stop) -> bool {
        frees(
            stop,
            &Sampled {
                agents: self,
                daemon,
            },
        )
    }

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

    fn answer_with_runs(
        &self,
        mut runs: Vec<QueueEntryId>,
        pressure: Pressure,
        pressed: Pressed,
    ) -> bool {
        let pause_room = match pauses(pressure, pressed) {
            true => (self.agent_queue).pause_room(self.host.pause_room()),
            false => 0,
        };
        while !runs.is_empty() {
            let weighed = self
                .agent_queue
                .weighed(std::time::Instant::now(), pause_room);
            let (candidates, others) = weighed.among(&runs);
            let overrun = Overrun {
                bytes: pressed.over,
                margin: pressed.left,
                shedding: false,
                runs: candidates,
                others,
            };
            let (id, answered) = match overrun::choose(&overrun) {
                Response::Pause(id) => {
                    let paused = self.pause_run_for(&id, pressure);
                    (id, paused)
                }
                Response::Stop(id) => {
                    let stopped = self.stop_run_for(&id, pressure);
                    (id, stopped)
                }
                Response::RideOut | Response::Nothing => return false,
            };
            if answered {
                return true;
            }
            runs.retain(|run| *run != id);
        }
        false
    }

    fn pause_run_for(&self, id: &QueueEntryId, pressure: Pressure) -> bool {
        let paused = self.agent_queue.pause_measured(id, pressure.reason());
        if paused {
            log!("{}: paused {id}", pressure.reason());
        }
        paused
    }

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

/// Never while full stall passes its stop level too, since the disk a pause
/// writes to thrashes already.
fn pauses(pressure: Pressure, pressed: Pressed) -> bool {
    matches!(pressure.reading(), PressureReading::InUse { .. }) && !pressed.stalled
}

pub(crate) fn runs_in_turn(stops: &[&Stop]) -> Vec<QueueEntryId> {
    let band = stops.first().map(|stop| stop.band);
    (stops.iter())
        .take_while(|stop| Some(stop.band) == band)
        .map_while(|stop| match &stop.work {
            Work::Run(id) => Some(id.clone()),
            Work::Job | Work::Demo(_) | Work::Agent { .. } => None,
        })
        .collect()
}

pub trait Holdings {
    fn run_using(&self, id: &QueueEntryId) -> Option<u64>;

    fn space_using(&self, space: &SpaceId) -> Option<u64>;

    fn demo_restarted(&self, execution: &ExecutionId) -> bool;
}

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
