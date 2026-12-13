//! Cleanup candidacy of any space: what keeps it from cleanup, and the
//! snapshot of a candidate, which its worktree's stage completes.
use super::Retention;
use crate::Spaces;
use crate::daemon::Daemon;
use crate::{
    cleanup::{Rule, Snapshot, Tree, signals},
    model::{CleanupReason, Space},
    process,
    removal::IdleRestore,
    spaces::snapshot,
    time::UnixTime,
};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_state::SpaceState;
use shoal_protocol::target_checks::cleanup::{self as claims, LiveCheck, Verdict};

struct Candidate {
    stopped_at: Option<UnixTime>,
    agent_blocked: bool,
}

impl Spaces {
    /// What keeps the space from every unattended removal: the first such
    /// claim of its state, read fresh, else a thread it opened that waits on
    /// another machine.
    pub async fn keep_reason(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<Retention>> {
        let state = self.recorded_state(id).await?;
        if let Some(retention) = state.retention.iter().find_map(Retention::of) {
            return Ok(Some(retention));
        }
        let waits = self.waits_elsewhere(daemon, id, &state).await?;
        Ok(waits.then_some(Retention::WaitingThread))
    }

    /// Read in one transaction.
    async fn recorded_state(&self, id: &SpaceId) -> Result<SpaceState> {
        let (id, records) = (id.to_owned(), self.records.clone());
        (self.store)
            .read(move |db| snapshot::state(db, &*records, &id))
            .await
    }

    /// Counts those here, and those on other machines, which keep its
    /// comments on their reviews, while its completion does not stand: `done`
    /// closed those there, so one whose close that machine never took, as
    /// while it stayed offline past the hub's hold, counts no longer.
    pub async fn waiting_threads(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<usize> {
        let here = daemon.coordination().waiting_here(id).await?;
        if self.completion(id).await?.is_some() {
            return Ok(here);
        }
        Ok(here + daemon.hub().waiting_elsewhere(id).await)
    }

    /// Whether a thread the space opened waits on another machine, which
    /// counts while its completion does not stand, as for
    /// [`Self::waiting_threads`].
    async fn waits_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        state: &SpaceState,
    ) -> Result<bool> {
        Ok(state.work.done.is_none() && daemon.hub().waiting_elsewhere(id).await > 0)
    }

    /// `cancelled` lists the restores a removal stopped.
    async fn recorded_candidate(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        rule: Rule,
        cancelled: &[IdleRestore],
    ) -> Result<Result<Candidate, CleanupReason>> {
        let id = &space.id;
        let state = self.recorded_state(id).await?;
        if let Some(reason) = (self.claimed(daemon, space, &state, rule, cancelled)).await? {
            return Ok(Err(reason));
        }
        if let Some(reason) = self.unrecorded_reason(daemon, space, &state, rule).await? {
            return Ok(Err(reason));
        }
        Ok(Ok(Candidate {
            stopped_at: self.agent_stopped_at(id).await?,
            agent_blocked: state.work.blocked && state.agent.own(),
        }))
    }

    /// The first claim of `state` that keeps the space from cleanup by
    /// `rule`, with what its live check confirms.
    async fn claimed(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        state: &SpaceState,
        rule: Rule,
        cancelled: &[IdleRestore],
    ) -> Result<Option<CleanupReason>> {
        for claim in &state.retention {
            let reason = match claims::verdict(claim, rule, state) {
                Verdict::Keeps(reason) => Some(reason),
                Verdict::Check(check) => self.live_check(daemon, space, check, cancelled).await?,
                Verdict::Ignored => None,
            };
            if reason.is_some() {
                return Ok(reason);
            }
        }
        Ok(None)
    }

    /// The reason that `check` confirms, if it does.
    async fn live_check(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        check: LiveCheck,
        cancelled: &[IdleRestore],
    ) -> Result<Option<CleanupReason>> {
        Ok(match check {
            LiveCheck::AgentRuns => (self.agent_runs(&space.id, cancelled).await?)
                .then_some(CleanupReason::AgentRunning),
            LiveCheck::AgentSaved => self.agent_saved(daemon, space, cancelled).await?,
            LiveCheck::AncestorCompleted => {
                (self.completed_ancestor(&space.id).await?).map(|ancestor| {
                    CleanupReason::AncestorCompleted {
                        workspace: ancestor.name,
                    }
                })
            }
            LiveCheck::PrWatch => {
                (daemon.links().pr_registration(&space.id).await?).map(|_| CleanupReason::PrWatch)
            }
        })
    }

    /// What keeps the space that its state does not record: a thread it
    /// opened waiting on another machine, a merge Git shows before its runs
    /// are looked up, and for idle cleanup its saved stopped commands and a
    /// coordinator on another machine that does its work.
    async fn unrecorded_reason(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        state: &SpaceState,
        rule: Rule,
    ) -> Result<Option<CleanupReason>> {
        let id = &space.id;
        if self.waits_elsewhere(daemon, id, state).await? {
            return Ok(Some(CleanupReason::WaitingThread));
        }
        // Merged cleanup reads the merge from Git, which can show it before
        // the poll that starts the lookup of its runs.
        if rule == Rule::Merged && daemon.merges().merged_unseen(id).await? {
            return Ok(Some(CleanupReason::MergeRuns));
        }
        if rule == Rule::Merged {
            return Ok(None);
        }
        if self.commands_saved(id).await? {
            return Ok(Some(CleanupReason::AwaitsResume));
        }
        if !state.agent.own() && self.coordinator_runs(daemon, id).await? {
            return Ok(Some(CleanupReason::ParentAgentRunning));
        }
        Ok(None)
    }

    /// Checks what Shoal records first, then the spaces below it besides
    /// those `gone`, then the worktree, whose processes are read from
    /// `users`.
    async fn idle_signals(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        cancelled: &[IdleRestore],
        users: &process::DirectoryUsers,
        gone: &[SpaceId],
    ) -> Result<Result<u64, CleanupReason>> {
        let stopped_at = match self
            .recorded_candidate(daemon, space, Rule::Idle, cancelled)
            .await?
        {
            Ok(candidate) => candidate.stopped_at,
            Err(reason) => return Ok(Err(reason)),
        };
        if self.has_spaces_below(daemon, &space.id, gone).await? {
            return Ok(Err(CleanupReason::SpacesBelow));
        }
        let head = match space.to_workspace() {
            Some(workspace) => match self
                .idle_worktree(daemon, workspace, cancelled, users)
                .await?
            {
                Ok(head) => Some(head),
                Err(reason) => return Ok(Err(reason)),
            },
            None => None,
        };
        Ok(Ok(self.signals_of(space, stopped_at, head.as_deref())))
    }

    /// A candidate is one that assignment state does not keep, with no space
    /// below it, since its removal would take their work too, and a
    /// worktree merged into the default branch and unused. The spaces
    /// `gone` no longer count as below it. Processes are read from `users`.
    async fn merged_signals(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        cancelled: &[IdleRestore],
        users: &process::DirectoryUsers,
        gone: &[SpaceId],
    ) -> Result<Option<u64>> {
        let Ok(candidate) = self
            .recorded_candidate(daemon, space, Rule::Merged, cancelled)
            .await?
        else {
            return Ok(None);
        };
        if self.has_spaces_below(daemon, &space.id, gone).await? {
            return Ok(None);
        }
        let head = match space.to_workspace() {
            Some(workspace) => match self
                .merged_worktree(daemon, workspace, candidate.agent_blocked, cancelled, users)
                .await?
            {
                Some(head) => Some(head),
                None => return Ok(None),
            },
            None => None,
        };
        Ok(Some(self.signals_of(
            space,
            candidate.stopped_at,
            head.as_deref(),
        )))
    }

    /// Compared on every pass, so a restore and a new stop between two
    /// passes start over.
    fn signals_of(&self, space: &Space, stopped_at: Option<UnixTime>, head: Option<&str>) -> u64 {
        signals(self.usage.activity(&space.id), stopped_at, head)
    }

    /// Processes in the worktree are read from `users`.
    pub async fn candidate_signals(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        rule: Rule,
        cancelled: &[IdleRestore],
        users: &process::DirectoryUsers,
    ) -> Result<Option<u64>> {
        match rule {
            Rule::Idle => Ok(self
                .idle_signals(daemon, space, cancelled, users, &[])
                .await?
                .ok()),
            Rule::Merged => (self.merged_signals(daemon, space, cancelled, users, &[])).await,
        }
    }

    /// Its signals and its worktree's files, which take a walk.
    pub async fn candidate_snapshot(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        rule: Rule,
        cancelled: &[IdleRestore],
        users: &process::DirectoryUsers,
    ) -> Result<Option<Snapshot>> {
        let Some(signals) = self
            .candidate_signals(daemon, space, rule, cancelled, users)
            .await?
        else {
            return Ok(None);
        };
        Ok(Some(Snapshot {
            rule,
            signals,
            tree: self.tree_of(space).await?.fingerprint,
        }))
    }

    pub async fn tree_of(&self, space: &Space) -> Result<Tree> {
        match space.worktree() {
            Some(worktree) => self.walk_worktree(worktree).await,
            None => Ok(Tree::EMPTY),
        }
    }

    /// Processes in the worktree are read from `users`. The spaces `gone`,
    /// which a cleanup run removes first, no longer count as below it.
    pub async fn idle_candidacy(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        users: &process::DirectoryUsers,
        gone: &[SpaceId],
    ) -> Result<Result<Snapshot, CleanupReason>> {
        let signals = match self.idle_signals(daemon, space, &[], users, gone).await? {
            Ok(signals) => signals,
            Err(reason) => return Ok(Err(reason)),
        };
        Ok(Ok(Snapshot {
            rule: Rule::Idle,
            signals,
            tree: self.tree_of(space).await?.fingerprint,
        }))
    }

    /// [`Self::idle_candidacy`] for merged cleanup, which says nothing of
    /// why it keeps a space.
    pub async fn merged_candidacy(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        users: &process::DirectoryUsers,
        gone: &[SpaceId],
    ) -> Result<Option<Snapshot>> {
        let Some(signals) = (self.merged_signals(daemon, space, &[], users, gone)).await? else {
            return Ok(None);
        };
        Ok(Some(Snapshot {
            rule: Rule::Merged,
            signals,
            tree: self.tree_of(space).await?.fingerprint,
        }))
    }

    /// `None` when what Shoal records, a space below it, or the worktree's
    /// commands, leases or a process `users` finds there, keeps it. The
    /// worktree's Git state and files are left to the full inspections when
    /// the timer starts and when it expires, which fail or differ after any
    /// change to them.
    pub async fn idle_timer_signals(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        users: &process::DirectoryUsers,
    ) -> Result<Option<u64>> {
        let Ok(candidate) = self
            .recorded_candidate(daemon, space, Rule::Idle, &[])
            .await?
        else {
            return Ok(None);
        };
        if self.has_spaces_below(daemon, &space.id, &[]).await? {
            return Ok(None);
        }
        let head = match space.worktree() {
            Some(worktree) => match self
                .idle_timer_worktree(daemon, &space.id, worktree, users)
                .await?
            {
                Some(head) => Some(head),
                None => return Ok(None),
            },
            None => None,
        };
        Ok(Some(self.signals_of(
            space,
            candidate.stopped_at,
            head.as_deref(),
        )))
    }

    /// The later of its recorded activity and its agent's last stop. `None`
    /// while neither is recorded.
    pub async fn last_used(&self, space: &Space) -> Result<Option<UnixTime>> {
        let stopped_at = self.agent_stopped_at(&space.id).await?;
        Ok(self.active_at(&space.id).await?.max(stopped_at))
    }

    /// Its idle delay when nothing keeps it. A failed inspection is reported
    /// as the reason.
    pub async fn cleanup_reason(&self, daemon: &dyn Daemon, space: &Space) -> CleanupReason {
        self.inspect_cleanup(daemon, space)
            .await
            .unwrap_or_else(|error| CleanupReason::InspectionFailed {
                error: format!("{error:#}"),
            })
    }

    async fn inspect_cleanup(&self, daemon: &dyn Daemon, space: &Space) -> Result<CleanupReason> {
        if let Some(reason) = space.worktree().and_then(crate::cleanup::not_ready) {
            return Ok(reason);
        }
        let users = process::DirectoryUsers::default();
        if let Err(reason) = self.idle_signals(daemon, space, &[], &users, &[]).await? {
            return Ok(reason);
        }
        let auto = daemon
            .settings()
            .space_settings(space)
            .await?
            .cleanup
            .auto
            .clone();
        Ok(if auto.enabled {
            CleanupReason::Idle {
                minutes: auto.idle_minutes,
            }
        } else {
            CleanupReason::IdleDisabled
        })
    }
}

#[cfg(test)]
mod tests;
