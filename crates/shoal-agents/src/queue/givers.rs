//! The running work that gives its memory back when higher-ranked work
//! takes it: idle agents the user is not engaged with, which sleep, and
//! `shoal run` commands. `docs/design/queue.md` says why the rest keeps its
//! memory.
use std::collections::HashMap;

use anyhow::Result;
use shoal_ids::execution_ids::ExecutionId;
use shoal_schedule::stopping::{Stop, StopOrder, Work};

use super::target::{Giver, Giving};
use crate::Agents;
use crate::control::idle_stop::Candidate;
use crate::daemon::Daemon;
use crate::engagement::FLOOR;
use crate::time::UnixTime;
use crate::turns::Turn;

impl Agents {
    /// The running work that gives its memory back, in stop order, each
    /// with what it holds and has yet to use, at `now`.
    pub async fn memory_givers(&self, daemon: &dyn Daemon, now: UnixTime) -> Result<Vec<Giver>> {
        // An agent with work in flight outside its process group counts as
        // working, as its sleep would find it.
        let effective = self.agent_turns().await?;
        let candidates = self.idle_candidates(daemon, &effective).await?;
        let turns: HashMap<ExecutionId, Turn> = (candidates.iter())
            .map(|candidate| (candidate.execution.clone(), candidate.turn))
            .collect();
        let order = self.stop_order(daemon, &turns).await;
        // A paused command gives what stays in RAM by a stop, once its
        // reclaim has shown what it freed.
        let commands: HashMap<_, _> = (self.agent_queue.running_measured().into_iter())
            .filter(|run| !run.reclaiming)
            .map(|run| {
                let cost = match run.paused {
                    true => run.using,
                    false => run.expected.max(run.using),
                };
                (run.id, cost)
            })
            .collect();
        let mut givers = Vec::new();
        for stop in order.stops() {
            let Some(band) = stop.band else {
                continue;
            };
            let giving = match &stop.work {
                // A seed build ranks above every space, so nothing takes
                // its memory.
                Work::Run(id) if stop.space.is_some() => {
                    (commands.get(id)).map(|cost| (Giving::Run(id.clone()), *cost))
                }
                Work::Agent { execution, .. } => {
                    let idle = (candidates.iter()).find(|idle| idle.execution == *execution);
                    match idle {
                        Some(idle) => self.sleeper(daemon, &order, stop, idle, now).await?,
                        None => None,
                    }
                }
                Work::Run(_) | Work::Demo(_) | Work::Job => None,
            };
            if let Some((work, cost)) = giving {
                givers.push(Giver { work, band, cost });
            }
        }
        Ok(givers)
    }

    /// What the idle `candidate`, which `stop` of `order` stops, gives
    /// back by sleeping for higher-ranked work at `now`, if it may: a heavy
    /// agent idle past the time its hooks take to settle, that the user is
    /// not engaged with, that no running agent works below and whose
    /// memory was sampled.
    async fn sleeper(
        &self,
        daemon: &dyn Daemon,
        order: &StopOrder,
        stop: &Stop,
        candidate: &Candidate,
        now: UnixTime,
    ) -> Result<Option<(Giving, u64)>> {
        let settling = candidate.turn.since + FLOOR > now;
        let below = order.with_agents_below(stop).len() > 1;
        if candidate.light || settling || below || self.engaged(&candidate.workspace_id).await? {
            return Ok(None);
        }
        let usage = daemon.spaces().workspace_usage(&candidate.workspace_id);
        let giving = Giving::Agent(candidate.execution.clone());
        Ok(usage.map(|usage| (giving, usage.freed_by_sleep_bytes())))
    }
}
