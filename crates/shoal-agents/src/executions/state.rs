//! What the daemon keeps in memory about executions while their wrappers are
//! connected: the channel that stops each, the agents they run, and the
//! scope tokens that act for them. It also keeps the executions whose end
//! the store refused, until reconciliation marks them unknown. Why the
//! daemon asked one to stop, how far its reported exit was recorded and how
//! far a restart of its agent got are records of the store.
//!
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
    /// Set once the daemon refuses new registrations.
    closed: watch::Sender<bool>,
    shutting_down: AtomicBool,
    /// Scope token → the execution it was issued to.
    scopes: Mutex<HashMap<ScopeToken, Caller>>,
}

/// What the connections lock guards.
#[derive(Default)]
struct Wrappers {
    /// Connected executions and the channel that asks their wrapper to stop.
    senders: HashMap<ExecutionId, watch::Sender<bool>>,
    /// Disconnected executions whose end the store refused.
    unrecorded: HashSet<ExecutionId>,
}

pub(super) fn registrations_closed() -> anyhow::Error {
    anyhow::anyhow!("the daemon is shutting down; retry once it restarts")
}

impl Executions {
    pub(super) fn watch_closure(&self) -> watch::Receiver<bool> {
        self.closed.subscribe()
    }

    /// Refuse a registration once the daemon closed registrations.
    pub fn ensure_accepting(&self) -> Result<()> {
        ensure!(!*self.closed.borrow(), registrations_closed());
        Ok(())
    }

    /// Take the connections lock. Registration and stops hold it across their
    /// store work, so an execution registers either before a stop lists it or
    /// after the stop's request reached it; external commands and agent
    /// lifetimes run without it.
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

    /// Drop the connection of `id` and what the daemon kept for it, returning
    /// whether it ran an agent.
    pub async fn disconnect(&self, id: &ExecutionId) -> bool {
        self.connections().await.disconnect(id).await
    }

    /// Refuse new registrations, as the daemon exits. Taking the connections
    /// lock lets a registration under way finish first.
    pub async fn close(&self) {
        let _connections = self.connections().await;
        self.closed.send_replace(true);
    }

    /// Before the daemon exits, refuse new registrations and mark it
    /// shutting down, returning the connections lock, which a registration
    /// under way released first.
    pub async fn shut_down(&self) -> Connections<'_> {
        let connections = self.connections().await;
        self.closed.send_replace(true);
        self.shutting_down.store(true, Ordering::Relaxed);
        connections
    }

    /// Set once shutdown starts asking executions to stop.
    pub fn shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::Relaxed)
    }

    /// Run `f` on the tracked agent of `id`, if there is one.
    pub async fn with_agent<R>(
        &self,
        id: &ExecutionId,
        f: impl FnOnce(&mut Agent) -> R,
    ) -> Option<R> {
        self.agents.lock().await.get_mut(id).map(f)
    }

    /// Run `f` on every tracked agent, by execution.
    pub async fn with_agents<R>(&self, f: impl FnOnce(&mut HashMap<ExecutionId, Agent>) -> R) -> R {
        f(&mut *self.agents.lock().await)
    }

    /// Bind a scope token to the execution it was issued to.
    pub async fn issue_scope(&self, token: ScopeToken, caller: Caller) {
        self.scopes.lock().await.insert(token, caller);
    }

    /// The execution a scope token was issued to, while it is connected.
    pub async fn scope(&self, token: &ScopeToken) -> Option<Caller> {
        self.scopes.lock().await.get(token).cloned()
    }

    /// Forget the scope tokens of a workspace that no longer exists.
    pub async fn forget_workspace(&self, workspace_id: &SpaceId) {
        self.scopes
            .lock()
            .await
            .retain(|_, caller| caller.space_id != *workspace_id);
    }

    /// The scope tokens issued, for tests that pause registration.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn scopes(&self) -> MutexGuard<'_, HashMap<ScopeToken, Caller>> {
        self.scopes.lock().await
    }

    /// Whether something holds the connections lock.
    #[cfg(any(test, feature = "test-support"))]
    pub fn connections_locked(&self) -> bool {
        self.connections.try_lock().is_err()
    }
}

/// The connections lock, held while registering or stopping executions.
pub struct Connections<'a> {
    executions: &'a Executions,
    wrappers: MutexGuard<'a, Wrappers>,
}

impl Connections<'_> {
    /// Refuse a registration once the daemon closed registrations.
    pub fn ensure_accepting(&self) -> Result<()> {
        self.executions.ensure_accepting()
    }

    /// Whether the wrapper of `id` is connected and listening.
    pub fn is_connected(&self, id: &ExecutionId) -> bool {
        self.wrappers
            .senders
            .get(id)
            .is_some_and(|sender| !sender.is_closed())
    }

    /// The channel that stops the wrapper of `id`.
    pub fn stop_channel(&self, id: &ExecutionId) -> Option<&watch::Sender<bool>> {
        self.wrappers.senders.get(id)
    }

    /// Give a wrapper its stop channel, starting as `stopped`, and let its
    /// scope token act for the execution.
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

    /// The executions whose wrapper is connected and listening.
    pub fn connected(&self) -> Vec<ExecutionId> {
        (self.wrappers.senders.iter())
            .filter(|(_, sender)| !sender.is_closed())
            .map(|(id, _)| id.to_owned())
            .collect()
    }

    /// Ask the connected wrapper of `id` to stop for the request its record
    /// keeps; the request cancels its recorded protection stop.
    pub async fn ask_to_stop(&self, id: &ExecutionId) -> Result<()> {
        let sender = (self.wrappers.senders.get(id)).context("execution is not connected")?;
        sender
            .send(true)
            .context("execution disconnected during stop")
    }

    /// Run `f` on every tracked agent, by execution.
    pub async fn with_agents<R>(&self, f: impl FnOnce(&mut HashMap<ExecutionId, Agent>) -> R) -> R {
        self.executions.with_agents(f).await
    }

    /// Disconnect `id`, whose end the store refused, as [`Self::disconnect`]
    /// does, leaving it for reconciliation.
    pub async fn leave_unrecorded(mut self, id: &ExecutionId) -> bool {
        self.wrappers.unrecorded.insert(id.to_owned());
        self.disconnect(id).await
    }

    /// Whether the end of `id` waits for reconciliation to mark it unknown.
    pub fn is_unrecorded(&self, id: &ExecutionId) -> bool {
        self.wrappers.unrecorded.contains(id)
    }

    /// The executions whose end the store refused.
    pub fn unrecorded_ends(&self) -> Vec<ExecutionId> {
        self.wrappers.unrecorded.iter().cloned().collect()
    }

    /// Forget the unrecorded ends `ids`, which reconciliation now sees.
    pub fn forget_unrecorded(&mut self, ids: &[ExecutionId]) {
        for id in ids {
            self.wrappers.unrecorded.remove(id);
        }
    }

    /// Drop the connection of `id`, then, without the lock, what the daemon
    /// kept for it, returning whether it ran an agent.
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
