use std::collections::{HashMap, HashSet};

use anyhow::Result;
use shoal_coordination::approvals::proposals;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_state::{ClaimRecords, HeldLeases};
use shoal_store::Read;
use shoal_store::State;
use shoal_store::among::Among;

use crate::daemon::Records;

pub(super) struct Claims {
    task: HashSet<SpaceId>,
    held: HashSet<SpaceId>,
    waiting_thread: HashSet<SpaceId>,
    pr_proposal: HashSet<SpaceId>,
    push_request: HashSet<SpaceId>,
    converting: HashSet<SpaceId>,
    merge_runs: HashSet<SpaceId>,
    stacked_base: HashSet<SpaceId>,
    queued_launch: HashSet<SpaceId>,
    pr_watch: HashSet<SpaceId>,
    issue: HashSet<SpaceId>,
    leases: HashMap<SpaceId, HeldLeases>,
    running_commands: HashSet<SpaceId>,
}

impl Claims {
    pub(super) fn read(db: &Read<'_>, records: &dyn Records, among: &Among) -> Result<Self> {
        let links = records.links();
        Ok(Self {
            task: crate::tasks::with_task_among(db.state(), among),
            held: crate::holds::held_among(db.state(), among),
            waiting_thread: shoal_coordination::threads::waiting_openers(db, among)?,
            pr_proposal: proposals::pull_pending_among(db, among)?,
            push_request: proposals::push_pending_among(db, among)?,
            converting: converting(db.state())?,
            stacked_base: stacked_bases(db.state(), records, among),
            merge_runs: links.awaiting_merge_runs(db.state(), among)?,
            queued_launch: records.queue().queued_launches(db.state(), among),
            pr_watch: links.watching_prs(db.state(), among)?,
            issue: links.with_assigned_issues(db.state(), among)?,
            leases: records.leases().held_leases(db.state(), among),
            running_commands: running_commands(db.state(), among)?,
        })
    }

    pub(super) fn of(&self, id: &SpaceId) -> ClaimRecords {
        ClaimRecords {
            task: self.task.contains(id),
            held: self.held.contains(id),
            waiting_thread: self.waiting_thread.contains(id),
            pr_proposal: self.pr_proposal.contains(id),
            push_request: self.push_request.contains(id),
            converting: self.converting.contains(id),
            merge_runs: self.merge_runs.contains(id),
            stacked_base: self.stacked_base.contains(id),
            queued_launch: self.queued_launch.contains(id),
            pr_watch: self.pr_watch.contains(id),
            issue: self.issue.contains(id),
            running_commands: self.running_commands.contains(id),
            leases: self.leases.get(id).copied().unwrap_or_default(),
            ..ClaimRecords::default()
        }
    }
}

fn running_commands(state: &State, among: &Among) -> Result<HashSet<SpaceId>> {
    Ok((shoal_store::executions_among(state, among)?.into_iter())
        .filter(|execution| execution.agent.is_none())
        .map(|execution| execution.space_id)
        .collect())
}

fn stacked_bases(state: &State, records: &dyn Records, among: &Among) -> HashSet<SpaceId> {
    (among.ids().iter())
        .filter(|id| crate::workspace::stack::takes_held_base(state, id))
        .filter(|id| records.links().awaits_pr_merges(state, id))
        .cloned()
        .collect()
}

fn converting(state: &shoal_store::State) -> Result<HashSet<SpaceId>> {
    let conversions = crate::conversions::pending::all_conversions(state)?.into_iter();
    Ok(conversions.map(|(space, _)| space).collect())
}
