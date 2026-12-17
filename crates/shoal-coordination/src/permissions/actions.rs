mod decisions;
use crate::{Coordination, daemon::Daemon};
use anyhow::{Result, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_daemon_base::permitted_actions::Action;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::approvals::action::ApprovalUse;
use shoal_protocol::scope_tokens::ScopeToken;
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use crate::{
    approvals::Undecided,
    config::permissions::{Acting, PermissionKey, Permissions},
    scope::Caller,
};
use shoal_protocol::approvals::{Asking, DecisionStatus, Grant, Reached};
use shoal_protocol::tool_calls::{ToolCall, ToolCallVerdict};

impl Coordination {
    pub async fn authorize_action(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        action: Action,
    ) -> Result<()> {
        self.take_action(daemon, caller, action, ApprovalUse::Take)
            .await
            .map(drop)
    }

    /// Every action that waits asks for its decision before any approval is
    /// used up, so none is taken until all may be.
    pub async fn authorize_actions(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        actions: Vec<Action>,
    ) -> Result<()> {
        self.check_actions(daemon, caller, actions.clone()).await?;
        for action in actions {
            self.authorize_action(daemon, caller, action).await?;
        }
        Ok(())
    }

    async fn check_actions(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        actions: Vec<Action>,
    ) -> Result<()> {
        let mut undecided = None;
        for action in actions {
            match self.check_action(daemon, caller, action).await {
                Ok(()) => {}
                Err(error) if error.is::<Undecided>() => {
                    undecided.get_or_insert(error);
                }
                Err(error) => return Err(error),
            }
        }
        undecided.map_or(Ok(()), Err)
    }

    /// Asking again for the same call reads and uses up the decision.
    pub async fn ask_tool_call(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        call: &ToolCall,
    ) -> Result<ToolCallVerdict> {
        let space = shoal_protocol::space_names::SpaceSelector::id(&caller.space_id);
        let action = Action {
            repository: self.space_repository(daemon, &space).await?,
            ..Action::new(PermissionKey::AgentToolCalls, call.action())
        };
        tool_call_verdict(
            self.take_action(daemon, caller, action, ApprovalUse::Take)
                .await,
        )
    }

    pub async fn authorize_ahead_of_queue(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        start: String,
        repository: Option<RepositoryId>,
    ) -> Result<()> {
        let start = format!("{start}, ahead of the queue");
        let action = Action {
            repository,
            ..Action::new(PermissionKey::SkipQueue, start)
        };
        self.authorize_action(daemon, caller, action).await
    }

    /// The approval names the space by its ID, since a number or a name may
    /// name another space later.
    pub async fn authorize_start_ahead_of_queue(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        starting: &str,
        selector: &shoal_protocol::space_names::SpaceSelector,
    ) -> Result<()> {
        let space = daemon.spaces().space(selector).await?;
        let start = format!("{starting} the agent of {} ({}) now", space.name, space.id);
        let repository = space.repository_id().cloned();
        self.authorize_ahead_of_queue(daemon, caller, start, repository)
            .await
    }

    pub async fn starts_ahead_of_queue(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &shoal_protocol::space_names::SpaceSelector,
    ) -> Result<bool> {
        let repository = self.space_repository(daemon, selector).await?;
        let permissions = self.caller_permissions(daemon, caller, repository.as_ref());
        Ok(permissions.await?.skip_queue.value == Acting::Direct)
    }

    pub async fn space_repository(
        &self,
        daemon: &dyn Daemon,
        selector: &shoal_protocol::space_names::SpaceSelector,
    ) -> Result<Option<RepositoryId>> {
        Ok(daemon
            .spaces()
            .space(selector)
            .await?
            .repository_id()
            .cloned()
            .as_ref()
            .cloned())
    }

    pub async fn administer(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        request: &impl serde::Serialize,
        repository: Option<RepositoryId>,
    ) -> Result<()> {
        let action = Action::request(PermissionKey::Admin, request, repository);
        self.authorize_action(daemon, caller, action).await
    }

    /// When an approval let the command proceed, its own requests take the
    /// same permission's actions with the returned scope token, without
    /// asking again.
    pub async fn grant_action(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        action: Action,
    ) -> Result<Option<ScopeToken>> {
        ensure!(
            Question::of_key(action.key).is_none(),
            "a command asks to reach each space outside its subtree by ID, never for {} as a whole",
            action.key
        );
        let grant = Grant {
            key: Some(action.key),
            ..caller.granted.clone().unwrap_or_default()
        };
        Ok(
            match self
                .take_action(daemon, caller, action, ApprovalUse::Take)
                .await?
            {
                Taken::Approved => Some(self.grants.issue(caller, grant)),
                Taken::AtOnce => None,
            },
        )
    }

    /// Every one that waits asks before any approval is used up, so a
    /// command that names several, under either question, waits for them all
    /// and asks for none of them again.
    pub async fn grant_reach(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        command: &str,
        asking: &[(Asking, String)],
    ) -> Result<Option<ScopeToken>> {
        let taking = self.reaching_actions(daemon, caller, command, asking);
        let taking = taking.await?;
        if taking.is_empty() {
            return Ok(None);
        }
        let actions = taking.iter().map(|(_, action)| action.clone()).collect();
        self.check_actions(daemon, caller, actions).await?;
        let mut grant = caller.granted.clone().unwrap_or_default();
        for (question, action) in taking {
            if let Some(reached) = action.reached.clone() {
                grant.take(question, reached);
            }
            self.take_action(daemon, caller, action, ApprovalUse::Take)
                .await?;
        }
        Ok(Some(self.grants.issue(caller, grant)))
    }

    async fn reaching_actions(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        command: &str,
        asking: &[(Asking, String)],
    ) -> Result<Vec<(Question, Action)>> {
        let mut actions: Vec<(Question, Action)> = Vec::new();
        for (Asking { question, reached }, shown) in asking {
            // One named twice, by its number and its ID, is one approval.
            let named = (actions.iter()).any(|(asked, action)| {
                asked == question && action.reached.as_ref() == Some(reached)
            });
            if !named
                && !self
                    .reaches_target(daemon, caller, reached, *question)
                    .await?
            {
                let action = reaching(*question, command, reached, shown);
                let action = Action {
                    reached: Some(reached.clone()),
                    ..Action::new(question.key(), action)
                };
                actions.push((*question, action));
            }
        }
        Ok(actions)
    }

    pub async fn refuse_denied(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        key: PermissionKey,
        repository: Option<&RepositoryId>,
    ) -> Result<()> {
        let permissions = self.caller_permissions(daemon, caller, repository).await?;
        match permissions.acting(key) {
            Acting::Deny => Err(denied(key.as_str(), &permissions, key)),
            Acting::Propose | Acting::Direct => Ok(()),
        }
    }

    pub async fn refuse_undirected(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        key: PermissionKey,
        repository: Option<&RepositoryId>,
    ) -> Result<()> {
        let permissions = self.caller_permissions(daemon, caller, repository).await?;
        match permissions.acting(key) {
            Acting::Direct => Ok(()),
            Acting::Propose | Acting::Deny => Err(denied(key.as_str(), &permissions, key)),
        }
    }

    /// An approval stays for the caller's own request to use up.
    pub async fn check_action(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        action: Action,
    ) -> Result<()> {
        self.take_action(daemon, caller, action, ApprovalUse::Check)
            .await
            .map(drop)
    }

    async fn take_action(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        action: Action,
        using: ApprovalUse,
    ) -> Result<Taken> {
        let permissions = self
            .caller_permissions(daemon, caller, action.repository.as_ref())
            .await?;
        match permissions.acting(action.key) {
            Acting::Direct => Ok(Taken::AtOnce),
            Acting::Deny => Err(denied(&action.action, &permissions, action.key)),
            Acting::Propose if caller.takes_granted(action.key) => Ok(Taken::AtOnce),
            Acting::Propose => {
                self.await_action_decision(daemon, caller, action, using)
                    .await
            }
        }
    }
}

fn tool_call_verdict(taken: Result<Taken>) -> Result<ToolCallVerdict> {
    let error = match taken {
        Ok(_) => return Ok(ToolCallVerdict::Allow),
        Err(error) => error,
    };
    if error.is::<Refused>() {
        return Ok(ToolCallVerdict::Reject);
    }
    match error.downcast::<Undecided>() {
        Ok(Undecided(request)) if request.status == DecisionStatus::Pending => {
            Ok(ToolCallVerdict::Pending(request))
        }
        Ok(_) => Ok(ToolCallVerdict::Reject),
        Err(error) => Err(error),
    }
}

#[derive(Debug)]
struct Refused(String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

fn denied(action: &str, permissions: &Permissions, key: PermissionKey) -> anyhow::Error {
    Refused(format!(
        "{action}: {}; ask the user to run it",
        permissions.cited(key)
    ))
    .into()
}

enum Taken {
    AtOnce,
    Approved,
}

const GRANT_LIFETIME: Duration = Duration::from_secs(60 * 60);

#[derive(Default)]
pub struct Grants(Mutex<HashMap<ScopeToken, (Caller, Instant)>>);

impl Grants {
    fn issue(&self, caller: &Caller, grant: Grant) -> ScopeToken {
        let token = ScopeToken::generate();
        let granted = Caller {
            granted: Some(grant),
            ..caller.clone()
        };
        let expires = Instant::now() + GRANT_LIFETIME;
        let mut grants = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        grants.retain(|_, (_, expiry)| *expiry > Instant::now());
        grants.insert(token.clone(), (granted, expires));
        token
    }

    pub fn caller(&self, token: &ScopeToken) -> Option<Caller> {
        let grants = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        (grants.get(token))
            .filter(|(_, expiry)| *expiry > Instant::now())
            .map(|(caller, _)| caller.clone())
    }
}

/// Names it by ID too, so that a request for another of the same number is
/// another.
fn reaching(question: Question, command: &str, reached: &Reached, shown: &str) -> String {
    let verb = match question {
        Question::Read => "reading",
        Question::Control => "reaching",
    };
    let id = match reached {
        Reached::Space { space } => space.as_str(),
        Reached::Worktree { worktree } => worktree.as_str(),
    };
    format!("{command}, {verb} {shown} ({id})")
}

#[cfg(test)]
mod tests;
