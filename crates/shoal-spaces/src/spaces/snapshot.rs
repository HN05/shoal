//! The snapshot of what the store records of a space, which its state
//! derives from: read in the caller's transaction, through `Records` for
//! what other subsystems record.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use shoal_core::execution::recovery::SavedKind;
use shoal_forge_types::items::link::ItemKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_state::{
    AgentRecords, ClaimRecords, CompletedAncestor, SpaceSnapshot, SpaceState,
};

use crate::daemon::Records;
use crate::model::{Completion, SpaceRef};
use crate::state::WorkspaceState;

/// How a read takes a completion that does not decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decoding {
    /// It fails the read, as cleanup's must, since such a record is a store
    /// defect.
    Strict,
    /// It reads as none, and the daemon log says why, so lists still show
    /// the space.
    Shown,
}

/// The state of the space `id`, as the store records it.
pub fn state(
    db: &Connection,
    records: &dyn Records,
    id: &SpaceId,
    decoding: Decoding,
) -> Result<SpaceState> {
    Ok(SpaceState::of(&read(db, records, id, decoding)?))
}

/// What the store records of the space `id`.
pub fn read(
    db: &Connection,
    records: &dyn Records,
    id: &SpaceId,
    decoding: Decoding,
) -> Result<SpaceSnapshot> {
    let ancestors = shoal_store::tree::ancestors(db, id)?;
    Ok(SpaceSnapshot {
        worktree: worktree_state(db, id)?,
        moving: super::export::records::carrying_phase(db, id)?,
        agent: agent_records(db, records, id)?,
        completion: completion(db, id, decoding)?,
        blocked: (crate::progress::current(db, id)?).is_some_and(|progress| progress.blocked()),
        claims: claim_records(db, records, id, &ancestors, decoding)?,
    })
}

fn completion(db: &Connection, id: &SpaceId, decoding: Decoding) -> Result<Option<Completion>> {
    let read = crate::spaces::done::rows::read(db, id);
    match decoding {
        Decoding::Strict => read,
        Decoding::Shown => Ok(crate::spaces::done::rows::shown(id, read)),
    }
}

/// None for a chat.
fn worktree_state(db: &Connection, id: &SpaceId) -> Result<Option<WorkspaceState>> {
    Ok(db
        .prepare_cached("SELECT state FROM workspaces WHERE id=?1")?
        .query_row([id], |row| row.get(0))
        .optional()?)
}

fn agent_records(db: &Connection, records: &dyn Records, id: &SpaceId) -> Result<AgentRecords> {
    let agent = records.turns().agent_record(db, id)?;
    let saved = saved_kinds(db, records, id)?;
    Ok(AgentRecords {
        executions: records.executions().agent_states(db, id)?,
        turn: agent.state.map(|status| status.state),
        restarting: agent.restarting,
        untracked: agent.untracked,
        queued: records.queue().pending_start(db, id)?,
        asleep: agent.asleep,
        recovery: saved.contains(&SavedKind::Stopped),
        last_session: saved.contains(&SavedKind::LastSession),
    })
}

/// The kind of each agent the space `id` saved.
fn saved_kinds(db: &Connection, records: &dyn Records, id: &SpaceId) -> Result<Vec<SavedKind>> {
    let saved = records.saved().of_space(db, id)?;
    Ok(saved.iter().map(|file| file.kind).collect())
}

fn claim_records(
    db: &Connection,
    records: &dyn Records,
    id: &SpaceId,
    ancestors: &[SpaceRef],
    decoding: Decoding,
) -> Result<ClaimRecords> {
    let issues = records
        .links()
        .assigned_items(db, id, Some(ItemKind::Issue))?;
    Ok(ClaimRecords {
        task: crate::tasks::task(db, id)?.flatten().is_some(),
        held: crate::holds::held(db, id)?,
        waiting_thread: shoal_coordination::threads::waiting_count(db, id)? > 0,
        pr_proposal: shoal_coordination::approvals::proposals::pull_pending(db, id)?,
        push_request: shoal_coordination::approvals::proposals::push_pending(db, id)?,
        chat_running: crate::chats::chat_runs_in(db, id)?,
        chat_recovery: chat_recovery(db, records, id)?,
        converting: crate::conversions::pending(db, id)?.is_some(),
        merge_runs: records.links().awaits_merge_runs(db, id)?,
        queued_launch: records.queue().has_queued_launch(db, id)?,
        completed_ancestor: completed_ancestor(db, ancestors, decoding)?,
        pr_watch: records.links().watches_prs(db, id)?,
        issue: !issues.is_empty(),
        above: above(db, records, ancestors)?,
        running_commands: crate::executions::runs_commands(db, id)?,
        leases: records.leases().held_leases(db, id)?,
    })
}

/// Whether a chat in the worktree of the space `id` saved a stopped agent,
/// which restores there.
fn chat_recovery(db: &Connection, records: &dyn Records, id: &SpaceId) -> Result<bool> {
    for chat in crate::chats::chats_within(db, id)? {
        if saved_kinds(db, records, &chat)?.contains(&SavedKind::Stopped) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The nearest of `ancestors` whose completion asked for cleanup. Whether
/// that completion stands at the space's HEAD is a live check.
fn completed_ancestor(
    db: &Connection,
    ancestors: &[SpaceRef],
    decoding: Decoding,
) -> Result<Option<CompletedAncestor>> {
    for ancestor in ancestors {
        let completion = completion(db, &ancestor.id, decoding)?;
        if completion.is_some_and(|completion| completion.cleanup) {
            return Ok(Some(CompletedAncestor {
                id: ancestor.id.clone(),
                name: ancestor.name.clone(),
            }));
        }
    }
    Ok(None)
}

/// The agent records of `ancestors`, in their order.
fn above(
    db: &Connection,
    records: &dyn Records,
    ancestors: &[SpaceRef],
) -> Result<Vec<AgentRecords>> {
    (ancestors.iter())
        .map(|ancestor| agent_records(db, records, &ancestor.id))
        .collect()
}

#[cfg(test)]
mod tests;
