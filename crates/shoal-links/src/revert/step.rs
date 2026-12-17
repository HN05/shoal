use anyhow::{Context, Result};
use shoal_daemon_base::{
    log,
    operations::supervision::{Binding, RecordedStep},
};
use shoal_protocol::links::revert::{RevertAction, RevertEvent};
use shoal_store::operations::OperationId;

use super::{
    decide::{Event, Next},
    finish,
    operation::{self, Stepped},
};
use crate::{Links, daemon::Daemon};

impl Links {
    /// Record what `event`, from the worker operation `worker`, says of the
    /// revert `id`'s last step, and return the step it takes next.
    pub async fn step_revert(
        &self,
        daemon: &dyn Daemon,
        id: OperationId,
        worker: String,
        event: RevertEvent,
    ) -> Result<RevertAction> {
        let live =
            (self.reverts.get(id)).with_context(|| format!("no worker carries out revert {id}"))?;
        let binding = Binding {
            claim: live.claim,
            worker,
        };
        let current = binding.clone();
        let (decision, stepped, event) = self
            .store
            .write(move |tx| {
                let (decision, stepped) =
                    operation::step(tx, id, &current, &Event::Worker(&event))?;
                Ok((decision, stepped, event))
            })
            .await?;
        if let RevertEvent::Opened { outcome } = event {
            live.opened.get_or_init(|| outcome);
        }
        match stepped {
            Stepped::Next(action) => {
                if matches!(decision.next, Next::Move(_)) {
                    self.operations
                        .recorded_step(&binding, RecordedStep::Advanced)?;
                }
                Ok(live.action(&self.operations, action).await)
            }
            Stepped::Ended { record, ending } => {
                let end = finish::ended(daemon, &record, ending, live.opened.get().cloned()).await;
                self.operations
                    .recorded_step(&binding, RecordedStep::Finished(end))?;
                Ok(RevertAction::End)
            }
        }
    }

    pub async fn cancel_revert(&self, operation: &str) -> Result<Option<bool>> {
        let operation = operation.to_owned();
        self.store
            .write(move |tx| {
                let Some(revert) = operation::of_operation(&tx.state(), &operation)? else {
                    return Ok(None);
                };
                let (decision, _) = operation::change(tx, &revert, &Event::Cancel)?;
                Ok(Some(decision.interrupt))
            })
            .await
    }

    /// Forget the revert `id`, whose worker never started.
    pub(super) async fn forget_revert(&self, id: OperationId) {
        let forgotten = (self.store)
            .write(move |tx| {
                crate::operations::LinkOperations::finish(tx, id);
                Ok(())
            })
            .await;
        if let Err(error) = forgotten {
            log!("revert {id} not forgotten: {error:#}");
        }
    }
}
