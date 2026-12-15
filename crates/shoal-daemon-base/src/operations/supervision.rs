use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Context, Result, ensure};
use futures_util::future::BoxFuture;
use shoal_interface_derive::interface;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_store::{Write, claims};
use tokio::sync::watch;

use super::{Entry, Operations, reserved::Reserved, worker};
use crate::{
    callers::Caller,
    claims::{Claim, ClaimId},
    log,
    protocol::operations::{Ended, OperationSpec, Order},
};

pub(crate) mod run;
use run::{Phase, Run};

#[interface]
pub trait Owner: Send + Sync {
    fn assign(&self, tx: &Write<'_>, previous: &Binding, next: &str) -> Result<()>;
    fn answered(&self, _body: &shoal_protocol::protocol::Body) {}
    fn recover(&self, lost: Binding, cancelled: bool) -> BoxFuture<'_, Result<Recovery>>;
}

#[derive(Clone)]
pub struct Binding {
    pub claim: ClaimId,
    pub worker: String,
}

pub enum RecordedStep {
    Advanced,
    Finished(Ended),
}

pub enum Recovery {
    Resume,
    Advanced,
    Finish(Ended),
}

pub fn worker_id(worker: &str) -> Result<(&str, Option<u64>)> {
    match worker.split_once('/') {
        Some((id, attempt)) => {
            let number = attempt.parse::<u64>()?;
            ensure!(number.to_string() == attempt, "invalid worker attempt");
            Ok((id, Some(number)))
        }
        None => Ok((worker, None)),
    }
}

impl Operations {
    pub fn recorded_step(&self, binding: &Binding, step: RecordedStep) -> Result<()> {
        let (id, attempt) = worker_id(&binding.worker)?;
        let attempt = attempt.context("the step lacks its worker attempt")?;
        let entry = self.get(id).context("the operation expired")?;
        entry.recorded_step(attempt, binding.claim, step)
    }
}

pub(super) async fn start(
    mut reservation: Reserved<'_>,
    spec: OperationSpec,
    claim: Claim,
    env: Option<BTreeMap<String, String>>,
    owner: Arc<dyn Owner>,
) -> Result<String> {
    let id = reservation.id().to_owned();
    let (operations, entry, caller) = reservation.parts();
    let gate = operations.gates.owned_operation().await;
    let mut supervisor = Supervisor {
        id: id.clone(),
        operations: operations.clone(),
        entry: entry.clone(),
        owner,
        claim,
        caller,
        env,
        order: Order {
            id: id.clone(),
            spec,
        },
    };
    supervisor.assign(1).await?;
    entry.supervise(Run::first(supervisor.claim.id()));
    let worker = supervisor.launch(false)?;
    reservation.started();
    tokio::spawn(async move {
        let end = supervisor.follow(worker).await;
        entry.finish(end);
        drop(supervisor);
        drop(gate);
        operations.expire(&id).await;
    });
    Ok(reservation.id().to_owned())
}

struct Supervisor {
    id: String,
    operations: Arc<Operations>,
    entry: Arc<Entry>,
    owner: Arc<dyn Owner>,
    claim: Claim,
    caller: Caller,
    env: Option<BTreeMap<String, String>>,
    order: Order,
}

enum Next {
    Running(Active),
    Finished(Ended),
    Recheck,
}

struct Active {
    worker: worker::Worker,
    token: ScopeToken,
    requests: watch::Sender<()>,
}

impl Supervisor {
    fn binding(&self) -> Binding {
        Binding {
            claim: self.claim.id(),
            worker: self.order.id.clone(),
        }
    }

    async fn assign(&mut self, attempt: u64) -> Result<()> {
        let previous = self.binding();
        let next = format!("{}/{attempt}", self.id);
        let owner = self.owner.clone();
        self.order.id = self
            .operations
            .store
            .write(move |tx| {
                ensure!(
                    tx.state()
                        .get::<claims::ClaimsKind>(&claims::key(previous.claim))
                        .is_some(),
                    "the operation lost its claim"
                );
                owner.assign(tx, &previous, &next)?;
                Ok(next)
            })
            .await?;
        Ok(())
    }

    fn launch(&self, cancelling: bool) -> Result<Active> {
        let (token, requests) = self
            .operations
            .issue_tracked(&self.caller, self.owner.clone());
        let mut worker = self
            .operations
            .start_worker(&self.order, self.env.clone(), Some(&token))
            .inspect_err(|_| self.operations.revoke(&token))?;
        self.entry.attach(&mut worker, cancelling);
        Ok(Active {
            worker,
            token,
            requests,
        })
    }

    async fn follow(&mut self, worker: Active) -> Ended {
        let mut active = Some(worker);
        let mut handled_cancel = false;
        loop {
            if let Some(worker) = active.take() {
                self.drain(worker).await;
                if let Some(end) = self.entry.run(Run::lost) {
                    return end;
                }
            }
            match self.recover(&mut handled_cancel).await {
                Next::Finished(end) => return end,
                Next::Running(worker) => active = Some(worker),
                Next::Recheck => (),
            }
        }
    }

    async fn recover(&mut self, handled_cancel: &mut bool) -> Next {
        let cancelled = self.entry.run(|run| run.cancelled);
        let recovery = self.owner.recover(self.binding(), cancelled).await;
        let wake = cancelled && !*handled_cancel;
        *handled_cancel = cancelled;
        match recovery {
            Ok(Recovery::Finish(end)) => {
                self.entry.run(Run::finish);
                return Next::Finished(end);
            }
            Err(error) => {
                log!("operation {} recovery failed: {error:#}", self.id);
                self.wait(cancelled, false).await;
                return Next::Recheck;
            }
            Ok(Recovery::Resume) => (),
            Ok(Recovery::Advanced) => self.entry.run(Run::advance),
        }
        if !self.wait(cancelled, wake).await {
            return Next::Recheck;
        }
        match self.replace(cancelled).await {
            Ok(Some(worker)) => Next::Running(worker),
            Ok(None) => Next::Recheck,
            Err(error) => {
                log!("operation {} replacement failed: {error:#}", self.id);
                self.entry.run(Run::lost);
                Next::Recheck
            }
        }
    }

    async fn drain(&self, active: Active) {
        worker::wait(self.entry.clone(), active.worker).await;
        self.operations.revoke(&active.token);
        active.requests.closed().await;
    }

    async fn wait(&self, cancelled: bool, wake: bool) -> bool {
        let mut changed = self.entry.watch();
        let delay = self
            .entry
            .run(|run| (run.cancelled == cancelled).then(|| run.retry()));
        let Some(delay) = delay else { return false };
        if !wake && !delay.is_zero() {
            tokio::select! {
                () = tokio::time::sleep(delay) => (),
                _ = changed.wait_for(|_| self.entry.run(|run| run.cancelled != cancelled)) => return false,
            }
        }
        self.entry.run(|run| run.phase == Phase::Waiting)
    }

    async fn replace(&mut self, cancelled: bool) -> Result<Option<Active>> {
        let attempt = self.entry.run(|run| run.attempt + 1);
        self.assign(attempt).await?;
        let launch = self.entry.run(|run| {
            run.assigned();
            run.phase == Phase::Running
        });
        launch.then(|| self.launch(cancelled)).transpose()
    }
}

#[cfg(test)]
mod tests;
