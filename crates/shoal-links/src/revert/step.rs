use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::log;
use shoal_protocol::links::revert::{RevertAction, RevertEvent};
use shoal_store::operations::OperationId;

use super::decide::Event;
use super::operation::{self, Stepped};
use crate::{Links, daemon::Daemon};

impl Links {
    /// Record what `event`, from the worker operation `worker`, says of the
    /// revert `id`'s last step, and return the step it takes next.
    pub async fn step_revert(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        id: OperationId,
        worker: String,
        event: RevertEvent,
    ) -> Result<RevertAction> {
        let stepped = (self.store)
            .write(move |tx| operation::step(tx, id, &worker, &Event::Worker(&event)))
            .await?;
        Ok(self.followed(daemon, stepped).await)
    }

    /// Cancel the revert the worker operation `worker` carries out, which
    /// undoes it until its PR starts to open; `None` when no revert has that
    /// worker. Whether the worker's step is interrupted otherwise.
    pub async fn cancel_revert(&self, daemon: &dyn Daemon, worker: &str) -> Result<Option<bool>> {
        let worker = worker.to_owned();
        let cancelled = (self.store)
            .write(move |tx| {
                let Some(revert) = operation::of_worker(&tx.state(), &worker)? else {
                    return Ok(None);
                };
                operation::change(tx, &revert, &Event::Cancel).map(Some)
            })
            .await?;
        let Some((decision, stepped)) = cancelled else {
            return Ok(None);
        };
        self.followed(daemon, stepped).await;
        Ok(Some(decision.interrupt))
    }

    /// The step a decision left its worker to take, once what an ended
    /// revert leaves behind is settled.
    pub(super) async fn followed(&self, daemon: &dyn Daemon, stepped: Stepped) -> RevertAction {
        match stepped {
            Stepped::Next(action) => action,
            Stepped::Ended { record, ending } => {
                RevertAction::End(super::finish::ended(daemon, &record, ending).await)
            }
        }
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
