use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use anyhow::{Result, bail};
use shoal_daemon_base::notifications::About;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::approvals::{ApprovalRequest, GateStep};
use tokio::task::{Id, JoinError, JoinSet};

use crate::{Gate, context, daemon::Daemon, log, store, subject};

pub(crate) const DENIALS: u32 = 3;

#[derive(Default)]
pub(crate) struct Gatekeeper {
    queued: tokio::sync::Notify,
    /// One lock per space and subject, so the requests of a session run one
    /// after another.
    sessions: Mutex<HashMap<(SpaceId, String), SessionLock>>,
}

type SessionLock = Arc<tokio::sync::Mutex<()>>;

impl Gatekeeper {
    fn session(&self, space: &SpaceId, subject: &str) -> SessionLock {
        let mut sessions = self.sessions.lock().unwrap();
        let key = (space.clone(), subject.to_owned());
        sessions.entry(key).or_default().clone()
    }

    fn release(&self, space: &SpaceId, subject: &str) {
        let mut sessions = self.sessions.lock().unwrap();
        let key = (space.clone(), subject.to_owned());
        if sessions
            .get(&key)
            .is_some_and(|lock| Arc::strong_count(lock) == 1)
        {
            sessions.remove(&key);
        }
    }
}

pub async fn run(gate: Arc<Gate>, daemon: Arc<dyn Daemon>) {
    gate.carry_out_stranded_allows(&*daemon).await;
    let mut runs = Runs::default();
    loop {
        let queued = gate.keeper.queued.notified();
        tokio::pin!(queued);
        queued.as_mut().enable();
        let requests = gate.requests.clone();
        let read = gate.store.read(move |tx| requests.deciding(tx));
        match gate.slow_record.pass("gate requests", read).await {
            Ok(deciding) => runs.start(&gate, &daemon, deciding),
            Err(error) => log!("requests for the gate: {error:#}"),
        }
        tokio::select! {
            () = &mut queued => {}
            Some(ended) = runs.running.join_next_with_id(), if !runs.running.is_empty() => {
                runs.end(&gate, &*daemon, ended).await;
            }
        }
    }
}

#[derive(Default)]
struct Runs {
    running: JoinSet<()>,
    requests: HashMap<Id, ApprovalRequest>,
}

impl Runs {
    fn start(
        &mut self,
        gate: &Arc<Gate>,
        daemon: &Arc<dyn Daemon>,
        requests: Vec<ApprovalRequest>,
    ) {
        for request in requests {
            if self.requests.values().any(|run| run.key == request.key) {
                continue;
            }
            let (gate, daemon, decided) = (gate.clone(), daemon.clone(), request.clone());
            self.spawn(request, async move {
                gate.decide_by_gate(&*daemon, decided).await
            });
        }
    }

    fn spawn(&mut self, request: ApprovalRequest, run: impl Future<Output = ()> + Send + 'static) {
        let task = self.running.spawn(run);
        self.requests.insert(task.id(), request);
    }

    /// A run that panicked denies its request as a failed run does, which
    /// would otherwise wait for the gate, out of the inbox, until a restart
    /// asked it again.
    async fn end(&mut self, gate: &Gate, daemon: &dyn Daemon, ended: Result<(Id, ()), JoinError>) {
        let id = match &ended {
            Ok((id, ())) => *id,
            Err(error) => error.id(),
        };
        let Some(request) = self.requests.remove(&id) else {
            return;
        };
        if let Err(error) = ended
            && error.is_panic()
        {
            log!(
                "approval {}: the gate's run panicked",
                request.number.approval()
            );
            let failure = "the gate's run failed unexpectedly".to_owned();
            (gate.conclude_gate_failure(daemon, &request, None, failure)).await;
        }
    }
}

impl Gate {
    pub async fn give_gate(&self, daemon: &dyn Daemon, request: &ApprovalRequest) -> Result<bool> {
        match &request.gate {
            Some(GateStep::Deciding) => return Ok(true),
            Some(
                GateStep::Allowed
                | GateStep::Unapplied { .. }
                | GateStep::Unjudged { .. }
                | GateStep::Escalated { .. },
            ) => return Ok(false),
            None if request.routed || !is_gated(daemon, request).await? => return Ok(false),
            None => {}
        }
        let (key, requests) = (request.key.clone(), self.requests.clone());
        let given = self.store.write(move |tx| requests.give(tx, &key)).await?;
        if given {
            self.keeper.queued.notify_one();
        }
        Ok(given)
    }

    pub async fn carry_out_stranded_allows(&self, daemon: &dyn Daemon) {
        let requests = self.requests.clone();
        let stranded = self.store.read(move |tx| requests.stranded(tx)).await;
        match stranded {
            Ok(stranded) => {
                for allowed in &stranded {
                    self.carry_out_allow(daemon, allowed).await;
                }
            }
            Err(error) => log!("requests the gate allowed: {error:#}"),
        }
    }

    pub async fn ensure_gate_hears(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
    ) -> Result<()> {
        if !is_gated(daemon, request).await? {
            return Ok(());
        }
        let (space, action) = (request.space_id.clone(), subject::action(request));
        let (denied, reason) = self
            .store
            .read(move |tx| store::denials(tx, &space, &action))
            .await?;
        if denied >= DENIALS {
            bail!(
                "the gate denied {} {denied} times, last because: {reason}; change it before \
                 asking again",
                request.subject()
            );
        }
        Ok(())
    }

    async fn decide_by_gate(&self, daemon: &dyn Daemon, request: ApprovalRequest) {
        let Ok(space) = daemon.spaces().space(&request.space_id).await else {
            return self.pass_on_unjudged(daemon, &request).await;
        };
        let subject = subject::Subject::in_space(&request, &space).await.key();
        // Taken before anything slow, so a session's requests keep their order.
        let session = (self
            .keeper
            .session(&request.space_id, &subject)
            .lock_owned())
        .await;
        if self.gate_still_decides(&request).await {
            self.decide_in_session(daemon, &request).await;
        }
        drop(session);
        self.keeper.release(&request.space_id, &subject);
    }

    async fn decide_in_session(&self, daemon: &dyn Daemon, request: &ApprovalRequest) {
        // The space may have gone while the session's earlier requests ran.
        if daemon.spaces().space(&request.space_id).await.is_err() {
            return self.pass_on_unjudged(daemon, request).await;
        }
        let case = match context::case(daemon, &self.forges, request).await {
            Ok(case) => case,
            Err(error) => return self.deny_unreadable(daemon, request, error).await,
        };
        let consulted = self.consult_gate(daemon, request, &case).await;
        // The space may have gone while the gate ran.
        match daemon.spaces().space(&request.space_id).await {
            Ok(_) => self.conclude_gate(daemon, request, &case, consulted).await,
            Err(_) => self.pass_on_unjudged(daemon, request).await,
        }
    }

    async fn deny_unreadable(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
        error: anyhow::Error,
    ) {
        log!(
            "approval {}: the gate cannot decide it: {error:#}",
            request.number.approval()
        );
        if error.downcast_ref::<context::Unavailable>().is_some() {
            report_unavailable_gate(daemon, request, &error).await;
        }
        let failure = format!("the gate could not be set up: {error:#}");
        (self.conclude_gate_failure(daemon, request, None, failure)).await;
    }

    /// The gate judges a space's work, and nobody is left to tell about a
    /// denial.
    async fn pass_on_unjudged(&self, daemon: &dyn Daemon, request: &ApprovalRequest) {
        let (key, requests) = (request.key.clone(), self.requests.clone());
        let unjudged = self
            .store
            .write(move |tx| requests.unjudged(tx, &key, "its space is gone"))
            .await;
        match unjudged {
            Ok(unjudged) => daemon.approvals().announce(&unjudged).await,
            Err(error) => log!("approval {}: {error:#}", request.number.approval()),
        }
    }

    async fn gate_still_decides(&self, request: &ApprovalRequest) -> bool {
        let (key, requests) = (request.key.clone(), self.requests.clone());
        match self.store.read(move |db| requests.request(db, &key)).await {
            Ok(Some(current)) => current.gate_decides(),
            Ok(None) => false,
            Err(error) => {
                log!("approval {}: {error:#}", request.number.approval());
                false
            }
        }
    }
}

async fn is_gated(daemon: &dyn Daemon, request: &ApprovalRequest) -> Result<bool> {
    let governing = request.governing();
    if governing.is_empty() {
        return Ok(false);
    }
    let space = daemon.spaces().space(&request.space_id).await?;
    let repository = (request.repository_id.as_ref()).or(space.repository_id());
    let permissions = daemon
        .permissions()
        .permissions(&request.space_id, repository)
        .await?;
    Ok(permissions.gated(&governing))
}

async fn report_unavailable_gate(
    daemon: &dyn Daemon,
    request: &ApprovalRequest,
    error: &anyhow::Error,
) {
    let about = About {
        name: request.space.clone(),
        id: Some(request.space_id.clone()),
        subject: None,
    };
    let message = format!(
        "the gate could not decide approval {}, which was denied: {error:#}; set [gate] agent \
         or agents.default to an AI tool with a review template, then run shoal config reload",
        request.number.approval()
    );
    let kind = AlertKind::GateUnavailable;
    daemon.notices().notify(about, kind, message).await;
}

#[cfg(test)]
mod tests;
