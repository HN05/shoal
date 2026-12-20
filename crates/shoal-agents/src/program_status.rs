//! The space's status for the terminal its agent runs in, through the Program
//! Status Protocol. The daemon decides each report and sends it to the agent's
//! execution wrapper once the wrapper says its terminal reads the protocol.
pub mod decision;
pub mod facts;
mod inputs;
#[cfg(any(test, feature = "test-support"))]
pub use inputs::watch as watch_inputs;

use std::time::Duration;

use shoal_protocol::program_status::ProgramStatus;
use shoal_store::watches::Watch;
use tokio::sync::watch;

use crate::agent::Agent;
use crate::execution_connection::Controls;
use crate::model::Space;
use crate::protocol::Control;
use crate::{Agents, daemon::Daemon};
use shoal_ids::execution_ids::ExecutionId;

/// Lets a burst of record changes settle into one report.
const SETTLE: Duration = Duration::from_millis(200);

/// The reports of one connected execution.
pub struct Reports {
    pub space: Space,
    pub execution: ExecutionId,
    /// The agent the execution runs; a command's space reports nothing.
    pub agent: Option<Agent>,
}

impl Reports {
    /// Send the space's status through `controls` each time it changes,
    /// once `wanted` says the wrapper reports it, until `ended`.
    pub async fn run(
        self,
        agents: &Agents,
        daemon: &dyn Daemon,
        controls: &Controls,
        mut wanted: watch::Receiver<bool>,
        mut ended: watch::Receiver<bool>,
    ) {
        let Some(agent) = &self.agent else {
            return;
        };
        tokio::select! {
            biased;
            _ = ended.wait_for(|ended| *ended) => return,
            Ok(_) = wanted.wait_for(|wanted| *wanted) => {}
        }
        let reports_itself = self.reports_itself(daemon, agent).await;
        let changes = inputs::watch(agents, &self.space.id, &self.execution);
        report(
            changes,
            ended,
            || self.status(agents, reports_itself),
            |status| async move {
                controls
                    .send(&Control::ProgramStatus { status })
                    .await
                    .is_ok()
            },
        )
        .await;
    }

    /// Whether `agent` reports its own turns to the terminal.
    async fn reports_itself(&self, daemon: &dyn Daemon, agent: &Agent) -> bool {
        let settings = daemon.settings().space_settings(&self.space).await;
        // Without its settings, Shoal reports what it knows of the agent too.
        settings.is_ok_and(|settings| {
            crate::agents::agent_integration(&settings, agent).reports_program_status()
        })
    }

    /// The space's status now; none once the space is gone or its records
    /// cannot be read.
    async fn status(&self, agents: &Agents, reports_itself: bool) -> Option<ProgramStatus> {
        let (space, execution) = (self.space.id.clone(), self.execution.clone());
        let operations = agents.operations.clone();
        let pushing = move |operation: &str| operations.runs(operation);
        let records = agents.records.clone();
        let facts = agents
            .store
            .read(move |db| facts::read(db, &*records, &space, &execution, &pushing))
            .await;
        let facts = facts.ok()??;
        Some(decision::status(&facts, reports_itself))
    }
}

async fn report<Read, SendReport>(
    mut changes: Watch,
    mut ended: watch::Receiver<bool>,
    mut read: impl FnMut() -> Read,
    mut send: impl FnMut(ProgramStatus) -> SendReport,
) where
    Read: Future<Output = Option<ProgramStatus>> + Send,
    SendReport: Future<Output = bool> + Send,
{
    let mut sent = None;
    loop {
        if let Some(status) = read().await.filter(|status| sent.as_ref() != Some(status)) {
            if !send(status.clone()).await {
                return;
            }
            sent = Some(status);
        }
        tokio::select! {
            biased;
            _ = ended.wait_for(|ended| *ended) => return,
            () = settled(&mut changes) => {}
        }
    }
}

async fn settled(changes: &mut Watch) {
    changes.changed().await;
    tokio::time::sleep(SETTLE).await;
    changes.drain();
}

#[cfg(test)]
pub mod tests;
