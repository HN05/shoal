//! Locks are taken in the order connections, agents. Agents are reached only
//! through closures, which cannot await another lock, or through
//! [`Connections`], which already holds the first.
use shoal_daemon_base::callers::Access;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::{AtomicBool, Ordering},
};

use anyhow::{Context, Result, ensure};
use tokio::sync::{Mutex, MutexGuard, watch};

use super::ExecutionKind;
use crate::control::Agent;
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::callers::ScopedExecution;

#[derive(Default)]
pub struct Executions {
    connections: Mutex<Wrappers>,
    agents: Mutex<HashMap<ExecutionId, Agent>>,
    closed: watch::Sender<bool>,
    shutting_down: AtomicBool,
    scopes: Mutex<HashMap<ScopeToken, Caller>>,
}

#[derive(Default)]
struct Wrappers {
    senders: HashMap<ExecutionId, watch::Sender<bool>>,
    unrecorded: HashSet<ExecutionId>,
}

pub(super) fn registrations_closed() -> anyhow::Error {
    anyhow::anyhow!("the daemon is shutting down; retry once it restarts")
}

impl Executions {
    pub(super) fn watch_closure(&self) -> watch::Receiver<bool> {
        self.closed.subscribe()
    }

    pub fn ensure_accepting(&self) -> Result<()> {
        ensure!(!*self.closed.borrow(), registrations_closed());
        Ok(())
    }

    /// Registration and stops hold the lock across their store work, so an
    /// execution registers either before a stop lists it or after the stop's
    /// request reached it. External commands and agent lifetimes run without
    /// it.
    pub async fn connections(&self) -> Connections<'_> {
        Connections {
            executions: self,
            wrappers: self.connections.lock().await,
        }
    }

    pub async fn is_connected(&self, id: &ExecutionId) -> bool {
        self.connections().await.is_connected(id)
    }

    pub async fn has_connections(&self) -> bool {
        !self.connections.lock().await.senders.is_empty()
    }

    pub async fn disconnect(&self, id: &ExecutionId) -> bool {
        self.connections().await.disconnect(id).await
    }

    /// Taking the connections lock lets a registration under way finish first.
    pub async fn close(&self) {
        let _connections = self.connections().await;
        self.closed.send_replace(true);
    }

    /// A registration under way released the returned lock first.
    pub async fn shut_down(&self) -> Connections<'_> {
        let connections = self.connections().await;
        self.closed.send_replace(true);
        self.shutting_down.store(true, Ordering::Relaxed);
        connections
    }

    pub fn shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::Relaxed)
    }

    pub async fn with_agent<R>(
        &self,
        id: &ExecutionId,
        f: impl FnOnce(&mut Agent) -> R,
    ) -> Option<R> {
        self.agents.lock().await.get_mut(id).map(f)
    }

    pub async fn with_agents<R>(&self, f: impl FnOnce(&mut HashMap<ExecutionId, Agent>) -> R) -> R {
        f(&mut *self.agents.lock().await)
    }

    pub async fn issue_scope(&self, token: ScopeToken, caller: Caller) {
        self.scopes.lock().await.insert(token, caller);
    }

    pub async fn scope(&self, token: &ScopeToken) -> Option<Caller> {
        self.scopes.lock().await.get(token).cloned()
    }

    pub async fn forget_workspace(&self, workspace_id: &SpaceId) {
        self.scopes
            .lock()
            .await
            .retain(|_, caller| caller.space_id != *workspace_id);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn scopes(&self) -> MutexGuard<'_, HashMap<ScopeToken, Caller>> {
        self.scopes.lock().await
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn connections_locked(&self) -> bool {
        self.connections.try_lock().is_err()
    }
}

pub struct Connections<'a> {
    executions: &'a Executions,
    wrappers: MutexGuard<'a, Wrappers>,
}

impl Connections<'_> {
    pub fn ensure_accepting(&self) -> Result<()> {
        self.executions.ensure_accepting()
    }

    pub fn is_connected(&self, id: &ExecutionId) -> bool {
        self.wrappers
            .senders
            .get(id)
            .is_some_and(|sender| !sender.is_closed())
    }

    pub fn stop_channel(&self, id: &ExecutionId) -> Option<&watch::Sender<bool>> {
        self.wrappers.senders.get(id)
    }

    pub async fn connect(
        &mut self,
        id: &ExecutionId,
        kind: ExecutionKind,
        workspace_id: &SpaceId,
        scope_token: ScopeToken,
        agent_execution: Option<ExecutionId>,
        stopped: bool,
    ) -> watch::Receiver<bool> {
        let (sender, stop) = watch::channel(stopped);
        self.wrappers.senders.insert(id.to_owned(), sender);
        self.executions
            .issue_scope(
                scope_token,
                Caller {
                    execution: Some(ScopedExecution {
                        id: id.to_owned(),
                        kind,
                        agent_execution,
                    }),
                    space_id: workspace_id.to_owned(),
                    granted: None,
                    access: Access::Full,
                    vouched: None,
                    device: None,
                },
            )
            .await;
        stop
    }

    pub fn connected(&self) -> Vec<ExecutionId> {
        (self.wrappers.senders.iter())
            .filter(|(_, sender)| !sender.is_closed())
            .map(|(id, _)| id.to_owned())
            .collect()
    }

    /// The request cancels the agent's recorded protection stop.
    pub async fn ask_to_stop(&self, id: &ExecutionId) -> Result<()> {
        let sender = (self.wrappers.senders.get(id)).context("execution is not connected")?;
        sender
            .send(true)
            .context("execution disconnected during stop")
    }

    pub async fn with_agents<R>(&self, f: impl FnOnce(&mut HashMap<ExecutionId, Agent>) -> R) -> R {
        self.executions.with_agents(f).await
    }

    pub async fn leave_unrecorded(mut self, id: &ExecutionId) -> bool {
        self.wrappers.unrecorded.insert(id.to_owned());
        self.disconnect(id).await
    }

    pub fn is_unrecorded(&self, id: &ExecutionId) -> bool {
        self.wrappers.unrecorded.contains(id)
    }

    pub fn unrecorded_ends(&self) -> Vec<ExecutionId> {
        self.wrappers.unrecorded.iter().cloned().collect()
    }

    pub fn forget_unrecorded(&mut self, ids: &[ExecutionId]) {
        for id in ids {
            self.wrappers.unrecorded.remove(id);
        }
    }

    pub async fn disconnect(mut self, id: &ExecutionId) -> bool {
        self.wrappers.senders.remove(id);
        let executions = self.executions;
        drop(self);
        let agent = (executions)
            .with_agents(|agents| agents.remove(id).is_some())
            .await;
        executions
            .scopes
            .lock()
            .await
            .retain(|_, caller| caller.execution_id() != Some(id));
        agent
    }
}
