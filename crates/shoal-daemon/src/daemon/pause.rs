//! Pausing and unpausing this machine, or another joined machine where the
//! hub carries the request. `docs/design/hub.md` says what a pause stops.
use crate::daemon::scope::Caller;
use shoal_protocol::agent_ends::EndCause;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use shoal_protocol::{
    hub::Member,
    pause::{Paused, Unpaused},
    protocol::{Body, MachineMethod, Operation},
};

use shoal_agents::pause::PauseStop;

use super::{Manager, log};

impl Manager {
    /// Pause the joined machine `machine` names, or this one: admit no new
    /// work, then [stop what runs](Self::stop_paused_work) in the
    /// background, which a hand-over may take minutes to finish.
    pub(super) async fn pause(self: &Arc<Self>, machine: Option<&str>) -> Result<Paused> {
        if let Some(machine) = self.hub.other_machine(&**self, machine).await? {
            let method = MachineMethod::PauseMachine { machine: None };
            let body = (self.ask_machine(&machine, method).await)
                .with_context(|| format!("pause machine {}", machine.name))?;
            return Paused::try_from(body);
        }
        let (since, stop) = self.agents.pause().await?;
        self.hub.capacity_changed();
        if let Some(stop) = stop {
            tokio::spawn(self.clone().stop_paused_work(stop));
        }
        Ok(Paused { since })
    }

    /// Stop what runs on this paused machine: the agents, handing the
    /// spaces with something to do over, the CI jobs, to rerun elsewhere,
    /// and the demos.
    async fn stop_paused_work(self: Arc<Self>, stop: PauseStop) {
        let ((), demos) = tokio::join!(
            self.agents.stop_for_pause(&*self, stop),
            self.demos.stop_all(&*self, EndCause::MachinePause),
        );
        if let Err(error) = demos {
            log!("pause: could not stop every demo: {error:#}");
        }
    }

    /// Run again the stop of the paused machine's work that an earlier
    /// daemon left unfinished, its hand-over included, once the wrappers
    /// that outlived it reattached.
    pub(super) async fn finish_interrupted_pause(self: Arc<Self>) {
        match self.agents.unfinished_pause_stop().await {
            Ok(Some(stop)) => self.stop_paused_work(stop).await,
            Ok(None) => {}
            Err(error) => log!("pause: the unfinished stop does not run again: {error:#}"),
        }
    }

    /// Unpause the joined machine `machine` names, or this one, which then
    /// admits work again.
    pub(super) async fn unpause(&self, machine: Option<&str>) -> Result<Unpaused> {
        if let Some(machine) = self.hub.other_machine(self, machine).await? {
            let method = MachineMethod::UnpauseMachine { machine: None };
            let body = (self.ask_machine(&machine, method).await)
                .with_context(|| format!("unpause machine {}", machine.name))?;
            return Unpaused::try_from(body);
        }
        let paused_since = self.agents.unpause(self).await?;
        self.hub.capacity_changed();
        Ok(Unpaused { paused_since })
    }

    /// What `machine` answers `method` with, as the user's, through the
    /// hub; it fails at once, naming the machine, while that machine is
    /// offline.
    pub(super) async fn ask_machine(
        &self,
        machine: &Member,
        method: MachineMethod,
    ) -> Result<Body> {
        let operation = Operation::Machine(method);
        (self
            .hub
            .ask_machine(self, machine, operation, Caller::root()))
        .await
    }
}
