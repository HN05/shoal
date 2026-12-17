use anyhow::{Context, Result};
use shoal_daemon_base::{
    log,
    operations::supervision::{Binding, RecordedStep},
};
use shoal_protocol::links::pull_opening::{PullOpeningAction, PullOpeningEvent};
use shoal_store::operations::OperationId;

use super::{
    decide::{Event, Next},
    finish,
    operation::{self, Stepped},
};
use crate::{Links, daemon::Daemon};

impl Links {
    pub async fn step_pull_opening(
        &self,
        daemon: &dyn Daemon,
        id: OperationId,
        worker: String,
        event: PullOpeningEvent,
    ) -> Result<PullOpeningAction> {
        let live = (self.pull_openings.get(id))
            .with_context(|| format!("no worker carries out PR opening {id}"))?;
        let binding = Binding {
            claim: live.claim,
            worker,
        };
        let current = binding.clone();
        let (decision, stepped) = (self.store)
            .write(move |tx| operation::step(tx, id, &current, &Event::Worker(&event)))
            .await?;
        match stepped {
            Stepped::Next(action) => {
                if matches!(decision.next, Next::Move(_)) {
                    let advanced = RecordedStep::Advanced;
                    self.operations.recorded_step(&binding, advanced)?;
                }
                Ok(action)
            }
            Stepped::Ended { record, ending } => {
                let end = finish::ended(daemon, &record, ending).await;
                let finished = RecordedStep::Finished(end);
                self.operations.recorded_step(&binding, finished)?;
                Ok(PullOpeningAction::End)
            }
        }
    }

    /// `None` when the operation carries out no opening, else whether the
    /// worker's step is interrupted.
    pub async fn cancel_pull_opening(&self, operation: &str) -> Result<Option<bool>> {
        let operation = operation.to_owned();
        (self.store)
            .write(move |tx| {
                let Some(opening) = operation::of_operation(&tx.state(), &operation)? else {
                    return Ok(None);
                };
                let (decision, _) = operation::change(tx, &opening, &Event::Cancel)?;
                Ok(Some(decision.interrupt))
            })
            .await
    }

    pub(super) async fn forget_pull_opening(&self, id: OperationId) {
        let forgotten = (self.store)
            .write(move |tx| {
                crate::operations::LinkOperations::finish(tx, id);
                Ok(())
            })
            .await;
        if let Err(error) = forgotten {
            log!("PR opening {id} not forgotten: {error:#}");
        }
    }
}
