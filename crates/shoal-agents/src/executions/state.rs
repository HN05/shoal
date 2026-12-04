//! What the daemon keeps in memory about executions while their wrappers are
//! connected: the channel that stops each, the agents they run, the restarts
//! that left their agent to a new wrapper, and the scope tokens that act for
//! them. Why the daemon asked one to stop and how far its reported exit was
//! recorded are phases of its record.
//!
//! Locks are taken in the order connections, agents, renewals. Agents and
//! renewals are reached only through closures, which cannot await another
//! lock, or through [`Connections`], which already holds the first.
use shoal_daemon_base::callers::Access;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use std::{
    collections::HashMap,
    sync::{
        Mutex as StdMutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context, Result, ensure};
use tokio::sync::{Mutex, MutexGuard, watch};

use super::ExecutionKind;
use crate::control::Agent;
use crate::control::Renewals;
use crate::control::forget_ended_renewals;
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::callers::ScopedExecution;

#[derive(Default)]
pub struct Executions {
    /// Connected executions and the channel that asks their wrapper to stop.
    connections: Mutex<HashMap<ExecutionId, watch::Sender<bool>>>,
    agents: Mutex<HashMap<ExecutionId, Agent>>,
    /// Restarts that start their agent in a new wrapper, by the execution
    /// the agent ran as, taken only with the agents lock held.
    renewals: StdMutex<Renewals>,
    /// Set once the daemon refuses new registrations.
    closed: AtomicBool,
    shutting_down: AtomicBool,
    /// Scope token → the execution it was issued to.
    scopes: Mutex<HashMap<ScopeToken, Caller>>,
}

impl Executions {
    /// Refuse a registration once the daemon closed registrations.
    pub fn ensure_accepting(&self) -> Result<()> {
        ensure!(
            !self.closed.load(Ordering::Relaxed),
            "the daemon is shutting down; retry once it restarts"
        );
        Ok(())
    }

    /// Take the connections lock. Registration and stops hold it across their
    /// store work, so an execution registers either before a stop lists it or
    /// after the stop's request reached it; external commands and agent
    /// lifetimes run without it.
    pub async fn connections(&self) -> Connections<'_> {
        Connections {
            executions: self,
            senders: self.connections.lock().await,
        }
    }

    pub async fn is_connected(&self, id: &ExecutionId) -> bool {
        self.connections().await.is_connected(id)
    }

    pub async fn has_connections(&self) -> bool {
        !self.connections.lock().await.is_empty()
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
        self.closed.store(true, Ordering::Relaxed);
    }

    /// Before the daemon exits, refuse new registrations and mark it
    /// shutting down, returning the connections lock, which a registration
    /// under way released first.
    pub async fn shut_down(&self) -> Connections<'_> {
        let connections = self.connections().await;
        self.closed.store(true, Ordering::Relaxed);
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

    /// Run `f` on every tracked agent and every restart that starts its
    /// agent in a new wrapper.
    pub async fn with_restarts<R>(
        &self,
        f: impl FnOnce(&mut HashMap<ExecutionId, Agent>, &mut Renewals) -> R,
    ) -> R {
        let mut agents = self.agents.lock().await;
        let mut renewals = self.renewals.lock().unwrap_or_else(PoisonError::into_inner);
        f(&mut agents, &mut renewals)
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
    senders: MutexGuard<'a, HashMap<ExecutionId, watch::Sender<bool>>>,
}

impl Connections<'_> {
    /// Refuse a registration once the daemon closed registrations.
    pub fn ensure_accepting(&self) -> Result<()> {
        self.executions.ensure_accepting()
    }

    /// Whether the wrapper of `id` is connected and listening.
    pub fn is_connected(&self, id: &ExecutionId) -> bool {
        self.senders
            .get(id)
            .is_some_and(|sender| !sender.is_closed())
    }

    /// The channel that stops the wrapper of `id`.
    pub fn stop_channel(&self, id: &ExecutionId) -> Option<&watch::Sender<bool>> {
        self.senders.get(id)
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
        self.senders.insert(id.to_owned(), sender);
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
                },
            )
            .await;
        stop
    }

    /// The executions whose wrapper is connected and listening.
    pub fn connected(&self) -> Vec<ExecutionId> {
        (self.senders.iter())
            .filter(|(_, sender)| !sender.is_closed())
            .map(|(id, _)| id.to_owned())
            .collect()
    }

    /// Ask the connected wrapper of `id` to stop for the request its record
    /// keeps, cancelling what its agent's connection keeps for an automatic
    /// restore; the request cancels its recorded protection stop.
    pub async fn ask_to_stop(&self, id: &ExecutionId) -> Result<()> {
        let sender = (self.senders.get(id)).context("execution is not connected")?;
        self.executions
            .with_agent(id, |agent| agent.cancel_recovery())
            .await;
        sender
            .send(true)
            .context("execution disconnected during stop")
    }

    /// Run `f` on every tracked agent, by execution.
    pub async fn with_agents<R>(&self, f: impl FnOnce(&mut HashMap<ExecutionId, Agent>) -> R) -> R {
        self.executions.with_agents(f).await
    }

    /// Run `f` on every tracked agent and every restart that starts its
    /// agent in a new wrapper.
    pub async fn with_restarts<R>(
        &self,
        f: impl FnOnce(&mut HashMap<ExecutionId, Agent>, &mut Renewals) -> R,
    ) -> R {
        self.executions.with_restarts(f).await
    }

    /// Drop the connection of `id`, then, without the lock, what the daemon
    /// kept for it, returning whether it ran an agent.
    pub async fn disconnect(mut self, id: &ExecutionId) -> bool {
        self.senders.remove(id);
        let executions = self.executions;
        drop(self);
        let agent = executions
            .with_restarts(|agents, renewals| {
                let agent = agents.remove(id).is_some();
                forget_ended_renewals(renewals, agents);
                agent
            })
            .await;
        executions
            .scopes
            .lock()
            .await
            .retain(|_, caller| caller.execution_id() != Some(id));
        agent
    }
}
