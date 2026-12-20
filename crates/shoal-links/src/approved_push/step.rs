use std::sync::Arc;

use anyhow::{Context, Result};
use shoal_daemon_base::operations::supervision::{Binding, RecordedStep};
use shoal_protocol::links::approved_push::{ApprovedPushAction, ApprovedPushEvent};
use shoal_store::operations::OperationId;

use super::{
    decide::{Event, Next},
    finish,
    operation::{self, Stepped},
};
use crate::{Links, daemon::Daemon};

impl Links {
    pub async fn step_approved_push(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        id: OperationId,
        worker: String,
        event: ApprovedPushEvent,
    ) -> Result<ApprovedPushAction> {
        let claim = (self.approved_pushes.get(id))
            .with_context(|| format!("no worker carries out approved push {id}"))?;
        let binding = Binding {
            claim: *claim,
            worker,
        };
        let (current, records) = (binding.clone(), self.records.clone());
        let (decision, stepped) = (self.store)
            .write(move |tx| {
                let event = Event::Worker(&event);
                operation::step(tx, records.approvals(), id, &current, &event)
            })
            .await?;
        let end = match stepped {
            Stepped::Worker(action) => return Ok(action),
            Stepped::Decide(record) => {
                if let Next::Move(_) = decision.next {
                    (self.operations).recorded_step(&binding, RecordedStep::Advanced)?;
                }
                (self.decide_pushed_request(daemon, id, *claim, &record)).await?
            }
            Stepped::Ended { record, ending } => finish::ended(self, daemon, &record, ending).await,
        };
        (self.operations).recorded_step(&binding, RecordedStep::Finished(end))?;
        Ok(ApprovedPushAction::End)
    }

    /// `None` when the operation carries out no approved push, else whether
    /// the worker's push is interrupted.
    pub async fn cancel_approved_push(&self, operation: &str) -> Result<Option<bool>> {
        let (operation, records) = (operation.to_owned(), self.records.clone());
        (self.store)
            .write(move |tx| {
                let Some(push) = operation::of_operation(&tx.state(), &operation)? else {
                    return Ok(None);
                };
                let cancel = &Event::Cancel;
                let (decision, _) = operation::change(tx, records.approvals(), &push, cancel)?;
                Ok(Some(decision.interrupt))
            })
            .await
    }
}
