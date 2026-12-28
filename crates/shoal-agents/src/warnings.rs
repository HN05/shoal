//! Message running agents when machine load nears a protection's stop
//! threshold, so they know of it before Shoal stops or cleans anything.
use std::collections::HashMap;

use shoal_daemon_base::{
    alerts::{About, AlertKind, NewAlert},
    conditions::{self, Condition, Ongoing},
    notifications,
};
use shoal_ids::space_ids::SpaceId;

use crate::{
    Agents,
    config::overload::Overload,
    daemon::Daemon,
    follow_ups::FollowUps,
    log,
    messages::{Queued, offer_in},
    shoal_dirs::Contents,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Signal {
    Memory,
    Cpu,
    Disk,
}

impl Signal {
    fn condition(self) -> Condition {
        match self {
            Self::Memory => Condition::MemoryPressure,
            Self::Cpu => Condition::BusyCpu,
            Self::Disk => Condition::LowDisk,
        }
    }
}

/// A warning's text: the load it reports, the queued entries it holds,
/// and, where the agent of a space can relieve it in a worktree it writes,
/// how; and what it is about, such as the filesystem that is low.
pub struct Warning {
    cause: String,
    load: String,
    holding: usize,
    remedy: Option<String>,
}

impl Warning {
    /// This warning, once its load holds `holding` queued entries.
    pub fn holding(self, holding: usize) -> Self {
        Self { holding, ..self }
    }

    fn ongoing(&self, signal: Signal) -> Ongoing {
        Ongoing::new(signal.condition(), self.cause.as_str())
    }

    /// Its alert for the agent of a space, which has write access to the
    /// worktree it works in as `writes` says. A remedy wakes the agent of a
    /// space that writes its worktree to act on it there; otherwise the warning waits for
    /// the agent's next activity, as its kind does. One that holds no queued
    /// entries is a heads-up that asks for nothing.
    fn for_space(&self, writes: bool) -> NewAlert {
        let load = match self.holding {
            0 => self.load.clone(),
            1 => format!("{} Shoal has delayed 1 queued entry.", self.load),
            holding => format!("{} Shoal has delayed {holding} queued entries.", self.load),
        };
        let warning = |text| NewAlert::shoal(AlertKind::LoadWarning, About::default(), text);
        match (&self.remedy, self.holding) {
            (Some(remedy), _) if writes => warning(format!("{load} {remedy}")).waking(true),
            (_, 0) => warning(format!("{load} {HEADS_UP}")),
            _ => warning(load),
        }
    }
}

/// Where one sample puts a signal.
pub enum Level {
    /// Past its warning threshold.
    High(Warning),
    /// Back below it for long enough that its return is news.
    Cleared,
}

/// Tell the machine's owner and each agent running here that `signal` is
/// past its warning threshold, once each until it clears, including agents
/// started meanwhile, as [`Warning::for_space`] gives it for the space. The
/// caller holds an operation.
pub async fn warn(agents: &Agents, daemon: &dyn Daemon, signal: Signal, warning: &Warning) {
    let writes: HashMap<SpaceId, bool> = running_agent_spaces(agents).await.into_iter().collect();
    let running: Vec<SpaceId> = writes.keys().cloned().collect();
    let recipients = notifications::owner_and(&running);
    let owners = warning
        .for_space(false)
        .while_ongoing(warning.ongoing(signal));
    if notifications::hearing(&agents.store.state(), &owners, &recipients).is_empty() {
        return;
    }
    let alerts: HashMap<SpaceId, NewAlert> = (writes.into_iter())
        .map(|(space, writes)| (space, warning.for_space(writes)))
        .collect();
    let records = agents.records.clone();
    let told = (agents.store).write(move |tx| {
        let (_, alerted) = notifications::tell_machine_in(tx, &owners, &recipients, |space| {
            let queued = offer_in(tx, &*records, space, &alerts[space], false)?;
            Ok(queued.map(Queued::recorded))
        })?;
        Ok(FollowUps::alerted(alerted))
    });
    match told.await {
        Ok(follow_ups) => agents.follow_up(daemon, follow_ups).await,
        Err(error) => log!("pressure warning not queued: {error:#}"),
    }
}

/// Whether agents heard of `signal`, for any cause, since it last cleared.
pub fn reported(agents: &Agents, signal: Signal) -> bool {
    !conditions::ended(&agents.store.state(), signal.condition(), |_| false).is_empty()
}

/// Count `signal` as news again for each cause it was reported for that
/// `lasts` no longer holds for. The caller holds an operation.
pub async fn clear(agents: &Agents, signal: Signal, lasts: impl Fn(&str) -> bool) {
    let ended = conditions::end(&agents.store, signal.condition(), lasts);
    if let Err(error) = ended.await {
        log!("the end of a pressure warning not recorded: {error:#}");
    }
}

/// Each space with a running agent, with whether it has write access to a
/// worktree, while it is recorded.
async fn running_agent_spaces(agents: &Agents) -> Vec<(SpaceId, bool)> {
    let running = agents.running_agent_workspaces().await;
    let state = agents.store.state();
    let writing = agents.records.spaces().writing_their_worktrees(&state);
    (running.into_iter())
        .filter(|id| shoal_store::spaces::exists(&state, id))
        .map(|id| {
            let writes = writing.contains(&id);
            (id, writes)
        })
        .collect()
}

/// What a warning without a remedy tells the agent: that it reports the
/// machine's load without asking the agent to change its work.
const HEADS_UP: &str = "No action needed.";

/// What a memory warning tells the agent of admission, which opens again
/// only once memory reads safe.
const HELD: &str =
    "Shoal delays new heavy agents, CI jobs and commands until memory pressure drops.";

/// The warning of memory pressure, the machine's or, where `limited`,
/// that of Shoal's work against its memory limit.
pub fn memory(settings: &Overload, limited: bool) -> Warning {
    let used = match limited {
        true => "RAM or Shoal's memory limit",
        false => "RAM",
    };
    let level = if cfg!(target_os = "macos") && !limited {
        "macOS reports high memory pressure. Shoal stops an agent if pressure becomes critical."
            .to_owned()
    } else if cfg!(target_os = "macos") {
        format!(
            "macOS reports high memory pressure or Shoal has used over {}% of its memory limit. Shoal stops an agent if pressure becomes critical or usage reaches {}% of the limit.",
            settings.warning.memory_used_percent, settings.memory.used_percent,
        )
    } else {
        format!(
            "Memory pressure is high. Usage exceeded {}% of {used}, or all tasks waited for memory at least {}% of the time. Shoal stops an agent if usage reaches {}% or all tasks wait for memory at least {}% of the time for {} seconds.",
            settings.warning.memory_used_percent,
            settings.warning.memory_stall_percent,
            settings.memory.used_percent,
            settings.memory.stall_percent,
            settings.memory.sustained_seconds,
        )
    };
    Warning {
        cause: String::new(),
        load: format!("{level} {HELD}"),
        holding: 0,
        remedy: None,
    }
}

pub fn cpu(settings: &Overload) -> Warning {
    Warning {
        cause: String::new(),
        load: format!(
            "CPU usage has exceeded {}% for {} seconds. Work may slow down. Shoal does not stop work for high CPU usage.",
            settings.warning.cpu_used_percent, settings.warning.cpu_sustained_seconds,
        ),
        holding: 0,
        remedy: None,
    }
}

/// `available` describes the filesystem with the least free space, which
/// `filesystem` identifies.
pub fn disk(settings: &Overload, filesystem: String, available: &str) -> Warning {
    Warning {
        cause: filesystem,
        load: format!(
            "Low disk space ({available}). Below {} GiB, Shoal stops agents and tracked commands.",
            settings.disk.stop_free_gib,
        ),
        holding: 0,
        remedy: Some(format!(
            "Once your builds finish, run `shoal cleanup outputs \"$SHOAL_SPACE\"` to reset your workspace's build output to the seed. Avoid large downloads. Leave Shoal's {} and {} untouched.",
            Contents::Caches.directory(),
            Contents::Seed.directory(),
        )),
    }
}

#[cfg(test)]
mod tests;
