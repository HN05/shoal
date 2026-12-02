//! The records that claim several spaces, read at once: those of the spaces
//! themselves, and of other subsystems through `Records`.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::Connection;
use shoal_coordination::approvals::proposals;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_state::{ClaimRecords, HeldLeases};
use shoal_store::among::Among;

use crate::daemon::Records;

/// The claims the records make on the spaces a read covers, other than
/// those that read the spaces above and the chats within.
pub(super) struct Claims {
    task: HashSet<SpaceId>,
    held: HashSet<SpaceId>,
    waiting_thread: HashSet<SpaceId>,
    pr_proposal: HashSet<SpaceId>,
    push_request: HashSet<SpaceId>,
    converting: HashSet<SpaceId>,
    merge_runs: HashSet<SpaceId>,
    queued_launch: HashSet<SpaceId>,
    pr_watch: HashSet<SpaceId>,
    issue: HashSet<SpaceId>,
    leases: HashMap<SpaceId, HeldLeases>,
    /// Of the spaces `around` covers, as its chats' claims read them.
    executions: Executions,
}

/// The spaces with any execution, and those of them where a command runs.
struct Executions {
    any: HashSet<SpaceId>,
    commands: HashSet<SpaceId>,
}

impl Claims {
    /// The claims on the spaces `among` covers, with the executions of the
    /// spaces `around` covers.
    pub(super) fn read(
        db: &Connection,
        records: &dyn Records,
        among: &Among,
        around: &Among,
    ) -> Result<Self> {
        let links = records.links();
        Ok(Self {
            task: crate::tasks::with_task_among(db, among)?,
            held: crate::holds::held_among(db, among)?,
            waiting_thread: shoal_coordination::threads::waiting_openers(db, among)?,
            pr_proposal: proposals::pull_pending_among(db, among)?,
            push_request: proposals::push_pending_among(db, among)?,
            converting: converting(db)?,
            merge_runs: links.awaiting_merge_runs(db, among)?,
            queued_launch: records.queue().queued_launches(db, among)?,
            pr_watch: links.watching_prs(db, among)?,
            issue: links.with_assigned_issues(db, among)?,
            leases: records.leases().held_leases(db, among)?,
            executions: Executions::read(db, around)?,
        })
    }

    /// The claims on the space `id`, with none that reads the spaces above
    /// or the chats within.
    pub(super) fn of(&self, id: &SpaceId) -> ClaimRecords {
        ClaimRecords {
            task: self.task.contains(id),
            held: self.held.contains(id),
            waiting_thread: self.waiting_thread.contains(id),
            pr_proposal: self.pr_proposal.contains(id),
            push_request: self.push_request.contains(id),
            converting: self.converting.contains(id),
            merge_runs: self.merge_runs.contains(id),
            queued_launch: self.queued_launch.contains(id),
            pr_watch: self.pr_watch.contains(id),
            issue: self.issue.contains(id),
            running_commands: self.executions.commands.contains(id),
            leases: self.leases.get(id).copied().unwrap_or_default(),
            ..ClaimRecords::default()
        }
    }

    /// Whether the space `id` records any execution.
    pub(super) fn executes(&self, id: &SpaceId) -> bool {
        self.executions.any.contains(id)
    }
}

impl Executions {
    fn read(db: &Connection, among: &Among) -> Result<Self> {
        let executions = shoal_store::executions_among(db, among)?;
        let commands = executions
            .iter()
            .filter(|execution| execution.agent.is_none());
        Ok(Self {
            commands: commands
                .map(|execution| execution.space_id.clone())
                .collect(),
            any: (executions.into_iter())
                .map(|execution| execution.space_id)
                .collect(),
        })
    }
}

/// The spaces whose conversion waits to restart their agent in the new
/// place, which every conversion does while it runs.
fn converting(db: &Connection) -> Result<HashSet<SpaceId>> {
    let conversions = crate::conversions::pending::all_conversions(db)?.into_iter();
    Ok(conversions.map(|(space, _)| space).collect())
}
