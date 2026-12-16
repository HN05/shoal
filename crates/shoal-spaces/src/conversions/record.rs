//! The store side of a conversion: giving a space a worktree's row or
//! taking it away.
use anyhow::{Context as _, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::signals::Wake;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{State, Write};
use std::path::PathBuf;

use crate::daemon::Records;
use crate::follow_ups::{FollowUp, FollowUps};
use crate::model::EventCause;
use crate::spaces::done::rows::StoredCompletion;

use super::pending::{Restart, forget, handed_over};
use crate::{
    config::{modes::ModeName, permissions::PermissionsConfig},
    {
        approvals::{drop_worktree_requests, release_decided_by},
        scope::tokens,
        spaces::records as spaces,
    },
};
use shoal_protocol::scope_tokens::ScopeToken;

/// The chat's row, which a failed conversion gives back: where it ran and
/// how its agent ran, its agent's scope token and its completion.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ChatRow {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scope_token: Option<ScopeToken>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    space_completion: Option<KeptCompletion>,
    #[serde(flatten)]
    columns: ChatColumns,
}

/// The chat's columns that name where it ran and how its agent ran.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct ChatColumns {
    id: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    root_dir: Option<PathBuf>,
    mode: ModeName,
    #[serde(default, skip_serializing_if = "PermissionsConfig::is_empty")]
    narrowing: PermissionsConfig,
}

/// The chat's completion, with its cleanup error and cause.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct KeptCompletion {
    record: StoredCompletion,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    cause: EventCause,
}

impl ChatRow {
    /// The permissions `--permission` gave the chat's agent.
    pub fn narrowing(&self) -> PermissionsConfig {
        self.columns.narrowing
    }

    /// The scope token the chat's agent ran with.
    pub fn scope_token(&self) -> Option<&ScopeToken> {
        self.scope_token.as_ref()
    }
}

/// Does nothing when a stop saved the chat meanwhile and no other agent tool
/// `switches` to take its work over. The chat's threads, approval requests
/// and unread messages become the workspace's, and its agent's scope token,
/// which it keeps, acts for the workspace until the agent restarts there.
/// Returns the row the chat had and the execution its agent runs as, or a
/// new one for a stopped chat.
pub fn replace_chat(
    tx: &Write<'_>,
    id: &SpaceId,
    (mode, narrowing): (&ModeName, &PermissionsConfig),
    switches: bool,
) -> Result<(ChatRow, ExecutionId)> {
    // A chat's executions run its agent and nothing else. Its worktree's
    // row is recorded already.
    let chat = shoal_store::spaces::exists(&tx.state(), id);
    let execution = (crate::executions::newest_execution(&tx.state(), id))
        .filter(|_| chat)
        .or_else(|| (chat && switches).then(ExecutionId::generate))
        .context("the chat was stopped meanwhile; it stays a chat")?;
    let row = chat_row(&tx.state(), id)?;
    forget_completion(tx, id)?;
    spaces::convert(tx, id, None, mode, narrowing)?;
    Ok((row, execution))
}

/// The agent restarts under a scope of its own, so the chat's `token`
/// goes. So do the tokens the chat issued, as a workspace's exported
/// environments go with its worktree when it becomes a chat. The
/// conversion moves on to the agent's restart as `restart` says, which
/// changes the space's agent.
pub fn relocated_chat(
    tx: &Write<'_>,
    id: &SpaceId,
    token: Option<&ScopeToken>,
    restart: Option<&Restart>,
) -> Result<FollowUps> {
    if let Some(token) = token {
        tokens::revoke_agent(tx, id, token)?;
    }
    tokens::revoke_issued(tx, id)?;
    handed_over(tx, id, restart)?;
    Ok(FollowUps::wake(Wake::Agents))
}

/// The workspace's completion, threads, approval requests and unread
/// messages return to the chat. Of its scope tokens only the chat's own
/// stays. The chat's agent runs on as the space's agent.
pub fn restore_chat(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &SpaceId,
    row: &ChatRow,
) -> Result<FollowUps> {
    // The chat's agent, which has yet to move, runs on as the chat's.
    records.executions().forget_command_executions(tx, id)?;
    let reads_ended = forget_worktree(tx, records, id)?;
    give_back_chat_row(tx, id, row)?;
    match &row.space_completion {
        Some(kept) => give_back_completion(tx, id, kept)?,
        None => forget_completion(tx, id)?,
    }
    forget(tx, id)?;
    Ok(FollowUps::wake(Wake::Agents).and(reads_ended))
}

/// The chat's agent restarts in its repository's checkout as `restart`,
/// as the conversion's next step, and the worktree goes for every space. The workspace's threads, unread messages and
/// action requests become the chat's, and what only a workspace has goes
/// with its row. The requests the workspace decided pass on to new
/// deciders, since a stopped chat decides none.
pub fn replace_workspace(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &SpaceId,
    chat: crate::lifecycle::Chat<'_>,
) -> Result<FollowUps> {
    // The environments the workspace exported go with its worktree, and the
    // chat's agent carries a token of its own.
    tokens::clear(tx, id)?;
    tokens::issue_agent(tx, id)?;
    drop_worktree_requests(tx, id)?;
    let released = release_decided_by(tx, id)?;
    if let Some(execution) = chat.restart {
        super::pending::record_chat_restart(tx, id, execution)?;
    }
    records.executions().forget_executions(tx, id)?;
    forget_completion(tx, id)?;
    let reads_ended = remove_worktree(tx, records, id)?;
    spaces::convert(tx, id, None, chat.mode, &chat.narrowing)?;
    Ok(FollowUps::call(FollowUp::PassOnReleased(released)).and(reads_ended))
}

/// The CI job's workspace `id` waits again as the space of its `task`, whose
/// claim gave way before the job started. What only a workspace has goes
/// with its row, the job's claim included.
pub fn return_to_task(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &SpaceId,
    task: crate::model::SpaceTask,
) -> Result<FollowUps> {
    tokens::clear(tx, id)?;
    drop_worktree_requests(tx, id)?;
    let released = release_decided_by(tx, id)?;
    records.jobs().forget_claim(tx, id);
    // The job's entry names the space and waits in it again, so only the
    // executions go: a job's workspace runs no agent.
    records.executions().forget_command_executions(tx, id)?;
    forget_completion(tx, id)?;
    let reads_ended = forget_worktree(tx, records, id)?;
    crate::tasks::return_to_task(tx, id, task)?;
    Ok(FollowUps::call(FollowUp::PassOnReleased(released)).and(reads_ended))
}

/// The space keeps no worktree, nor the ports and permits that went with
/// it, nor pending reviews of its work, which none could submit without
/// it, and what built on it builds on its base. Returns what tells the
/// spaces that read it.
fn forget_worktree(tx: &Write<'_>, records: &dyn Records, id: &SpaceId) -> Result<FollowUps> {
    records.leases().release_ports_and_permits(tx, id);
    records.reviews().cancel_pending_reviews_of(tx, id)?;
    let taken = std::slice::from_ref(id);
    let own: Vec<_> = shoal_store::spaces::worktree_of(&tx.state(), id)
        .into_iter()
        .collect();
    let reads_ended = crate::accesses::records::told_of_going(&tx.state(), id, taken, &own);
    crate::spaces::records::leave_worktrees(tx, id, taken, &own)?;
    // A worktree another space holds stays, and the space no longer works
    // there.
    crate::spaces::records::work_in(tx, id, None);
    Ok(reads_ended)
}

/// The worktree of the space `id` goes for every space, with the ports and
/// permits that went with it and pending reviews of its work. Returns what
/// tells the other spaces with access to it that their access ended.
fn remove_worktree(tx: &Write<'_>, records: &dyn Records, id: &SpaceId) -> Result<FollowUps> {
    records.leases().release_ports_and_permits(tx, id);
    records.reviews().cancel_pending_reviews_of(tx, id)?;
    let Some(worktree) = shoal_store::spaces::worktree_of(&tx.state(), id) else {
        return Ok(FollowUps::default());
    };
    let told = crate::accesses::records::told_of_removal(&tx.state(), &worktree, Some(id));
    crate::spaces::records::work_in(tx, id, None);
    crate::spaces::records::remove_worktree(tx, &worktree)?;
    Ok(told)
}

/// The chat's `kept` completion takes the place of the workspace's, which
/// it replaces rather than withdraws: a withdrawal journals at the commit,
/// after the completion that follows it.
fn give_back_completion(tx: &Write<'_>, id: &SpaceId, kept: &KeptCompletion) -> Result<()> {
    let completion = kept.record.clone().completion(kept.error.clone());
    crate::spaces::done::rows::write(tx, id, &completion, kept.cause)
}

/// The completion ends with the kind the space had.
fn forget_completion(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    crate::spaces::done::rows::forget(tx, id);
    Ok(())
}

fn chat_row(state: &State, id: &SpaceId) -> Result<ChatRow> {
    Ok(ChatRow {
        scope_token: tokens::agent_token(state, id),
        space_completion: kept_completion(state, id),
        columns: chat_columns(state, id)?,
    })
}

/// The chat's columns, by name.
fn chat_columns(state: &State, id: &SpaceId) -> Result<ChatColumns> {
    let space = shoal_store::spaces::space(state, id).with_context(|| format!("no chat {id}"))?;
    let mode = (space.record.mode.clone()).with_context(|| format!("chat {id} has no mode"))?;
    Ok(ChatColumns {
        id: space.id.clone(),
        root_dir: space.root_dir.clone(),
        mode,
        narrowing: shoal_store::narrowings::assigned(space.narrowing.clone())?,
    })
}

fn kept_completion(state: &State, id: &SpaceId) -> Option<KeptCompletion> {
    let (completion, cause) = crate::spaces::done::rows::read_with_cause(state, id)?;
    let (record, error) = StoredCompletion::split(&completion);
    Some(KeptCompletion {
        record,
        error,
        cause,
    })
}

fn give_back_chat_row(tx: &Write<'_>, id: &SpaceId, row: &ChatRow) -> Result<()> {
    let ChatColumns {
        root_dir,
        mode,
        narrowing,
        ..
    } = &row.columns;
    spaces::convert(tx, id, root_dir.as_deref(), mode, narrowing)?;
    tokens::clear(tx, id)?;
    match &row.scope_token {
        Some(token) => tokens::record_agent(tx, id, token),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests;
