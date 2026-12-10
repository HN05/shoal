//! Actions a permission key governs, reaching a space outside the
//! caller's subtree among them.
use crate::approvals::ApprovalRequestExt;
use crate::{Coordination, daemon::Daemon};
use anyhow::{Result, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_daemon_base::permitted_actions::Action;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::config::repo::Lifetime;
use shoal_protocol::scope_tokens::ScopeToken;
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use crate::{
    approvals::{
        ActionSpecification, ApprovalRequest, Specification, Target, Undecided, request_action,
    },
    config::permissions::{Acting, PermissionKey, Permissions},
    scope::Caller,
};
use shoal_protocol::approvals::{Asking, DecisionStatus, Grant, Reached};
use shoal_protocol::tool_calls::{ToolCall, ToolCallVerdict};

impl Coordination {
    /// Let `caller` take `action` as its space's permission for the action's
    /// key allows: at once, once a decision approves the request it makes,
    /// which lets the action proceed once, or not at all. The user takes
    /// every action.
    pub async fn authorize_action(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        action: Action,
    ) -> Result<()> {
        self.take_action(daemon, caller, action, Use::Take)
            .await
            .map(drop)
    }

    /// [`Self::authorize_action`] for each of `actions`, which `caller`
    /// takes together: every one that waits asks for its decision before
    /// any approval is used up, so none is taken until all may be.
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

    /// Check that `caller` may take each of `actions`: every one that
    /// waits asks for its decision, and none is taken.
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

    /// The verdict on `call`, a tool call of the agent `caller` serves over
    /// ACP, as its space's `agent_tool_calls` permission says: at once, or
    /// from the decision of the request it makes, which asking again for
    /// the same call reads and uses up.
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
        tool_call_verdict(self.take_action(daemon, caller, action, Use::Take).await)
    }

    /// Let `caller` `start` an agent, a command or a job in `repository`
    /// ahead of the queue, regardless of `max_heavy_agents` and memory, as
    /// its `skip_queue` permission allows.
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

    /// [`Self::authorize_ahead_of_queue`] for `starting` the agent of the
    /// space `selector` names, which the approval names by its ID, since a
    /// number or a name may name another space later.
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

    /// Whether `caller` starts the agent of the space `selector` names past
    /// the agent limits without asking, as its `skip_queue` permission at
    /// `direct` lets it.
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

    /// The repository of the space `selector` names, which an action on it
    /// is in; none for a chat without one.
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

    /// Let `caller` send `request`, which the `admin` permission governs,
    /// in `repository`, as [`Self::authorize_action`] lets it take an action.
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

    /// [`Self::authorize_action`] for a command the caller runs itself,
    /// whose own requests may take actions the same permission governs: a
    /// scope token for them, when an approval let the command proceed,
    /// with which they take those actions without asking again.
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
            match self.take_action(daemon, caller, action, Use::Take).await? {
                Taken::Approved => Some(self.grants.issue(caller, grant)),
                Taken::AtOnce => None,
            },
        )
    }

    /// Let `caller`'s command `command` read or control each space or
    /// worktree `asking` names, as text for people `shown` names it,
    /// outside its reach, a space with the spaces below it, as its
    /// permission for the question allows: at once, or with a scope token
    /// for the command's requests once a decision approves the request it
    /// makes for each, which binds the space or worktree by ID.
    /// Every one that waits asks before any approval is used up, so a
    /// command that names several, under either question, waits for them
    /// all and asks for none of them again.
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
            self.take_action(daemon, caller, action, Use::Take).await?;
        }
        Ok(Some(self.grants.issue(caller, grant)))
    }

    /// The action, with its question, that `caller`'s command `command`
    /// takes for each space or worktree `asking` names that it does not
    /// answer yes to the question for yet.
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

    /// Refuse `caller` the actions `key` governs in `repository` where its
    /// space's permission is `deny`, before the work that names one, such
    /// as reading what approving it binds.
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

    /// Refuse `caller` the actions `key` governs in `repository` unless its
    /// space's permission is `direct`, for an action that cannot wait for a
    /// decision.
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

    /// Refuse `caller` `action` as a check before taking it, which a
    /// request of its own takes: as [`Self::authorize_action`] does, but an
    /// approval stays for that request to use up.
    pub async fn check_action(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        action: Action,
    ) -> Result<()> {
        self.take_action(daemon, caller, action, Use::Leave)
            .await
            .map(drop)
    }

    /// Take `action` for `caller`, saying whether an approval let it, which
    /// `using` says whether to use up.
    async fn take_action(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        action: Action,
        using: Use,
    ) -> Result<Taken> {
        let permissions = self
            .caller_permissions(daemon, caller, action.repository.as_ref())
            .await?;
        match permissions.acting(action.key) {
            Acting::Direct => Ok(Taken::AtOnce),
            Acting::Deny => Err(denied(&action.action, &permissions, action.key)),
            Acting::Propose if caller.takes_granted(action.key) => Ok(Taken::AtOnce),
            // Its approval requests live on its own machine.
            Acting::Propose if caller.vouched.is_some() => {
                Err(proposed_elsewhere(&action.action, &permissions, action.key))
            }
            Acting::Propose => {
                self.await_action_decision(daemon, caller, action, using)
                    .await
            }
        }
    }

    /// Request approval of `action` for `caller`'s space, refusing until it
    /// is approved, and using up the approval once it is where `using` says.
    async fn await_action_decision(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        action: Action,
        using: Use,
    ) -> Result<Taken> {
        let request = action_request(caller, action);
        let takes = using == Use::Take;
        let undecided = self
            .store
            .write(move |tx| request_action(tx, request, takes))
            .await?;
        match undecided {
            Some(request) => {
                self.notify_approval(daemon, &request).await;
                Err(Undecided(Box::new(request)).into())
            }
            None => Ok(Taken::Approved),
        }
    }
}

/// The verdict on a tool call from `taken`, the result of taking its
/// action: allowed at once or by an approval, waiting for a pending
/// request, or rejected by its permission or a decision.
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

/// An action that a permission refuses outright.
#[derive(Debug)]
struct Refused(String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// The refusal of `action`, which `key` governs and `permissions` deny.
fn denied(action: &str, permissions: &Permissions, key: PermissionKey) -> anyhow::Error {
    Refused(format!(
        "{action}: {}; ask the user to run it",
        permissions.cited(key)
    ))
    .into()
}

/// The refusal of `action` to a space on another machine whose `key`
/// asks approval for it, which a request from there cannot ask here.
fn proposed_elsewhere(
    action: &str,
    permissions: &Permissions,
    key: PermissionKey,
) -> anyhow::Error {
    Refused(format!(
        "{action}: {}, and approval cannot be asked for a space on another machine; ask the user to run it",
        permissions.cited(key)
    ))
    .into()
}

/// Whether taking an action uses up the approval that lets it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Take,
    /// A check before the action leaves it for the action.
    Leave,
}

/// How a caller took an action.
enum Taken {
    /// Its permission let it.
    AtOnce,
    /// A decision approved the request it made.
    Approved,
}

/// How long a command an approval let proceed may take the actions of its
/// permission without asking again.
const GRANT_LIFETIME: Duration = Duration::from_secs(60 * 60);

/// The scope tokens approvals of commands handed out, each standing for the
/// caller that asked, granted the approved action's permission, until it
/// expires.
#[derive(Default)]
pub struct Grants(Mutex<HashMap<ScopeToken, (Caller, Instant)>>);

impl Grants {
    /// A new token for `caller`, granted `grant`.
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

    /// The caller `token` stands for, while its grant lasts.
    pub fn caller(&self, token: &ScopeToken) -> Option<Caller> {
        let grants = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        (grants.get(token))
            .filter(|(_, expiry)| *expiry > Instant::now())
            .map(|(caller, _)| caller.clone())
    }
}

/// The action of `command` taking `reached`, which text for people names
/// as `shown`, for `question`, which names it by ID too, so that a request
/// for another of the same number is another.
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

/// The request `caller`'s space makes for `action`, which names the
/// permission that made it ask.
fn action_request(caller: &Caller, action: Action) -> ApprovalRequest {
    let reason = format!("its {} permission is \"propose\"", action.key);
    ApprovalRequest::new(
        &caller.space_id,
        Target::Action(action.key),
        &action.action,
        Specification::Action(ActionSpecification {
            action: action.action.clone(),
            repository: action.repository,
            space: action.reached.as_ref().and_then(|reached| match reached {
                Reached::Space { space } => Some(space.clone()),
                Reached::Worktree { .. } => None,
            }),
            worktree: action.reached.and_then(|reached| match reached {
                Reached::Worktree { worktree } => Some(worktree),
                Reached::Space { .. } => None,
            }),
            detail: action.detail,
        }),
        Lifetime::Lease,
        Some(&reason),
    )
}

#[cfg(test)]
mod tests;
