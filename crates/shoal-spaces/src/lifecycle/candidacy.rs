//! Cleanup candidacy of any space: what keeps it from cleanup, and the
//! snapshot of a candidate, which its worktree's stage completes.
use super::Retention;
use super::space_removal::{AgentState, SpaceAgent};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::{
    cleanup::{Rule, Snapshot, Tree, signals},
    model::{CleanupReason, Space},
    process,
    removal::IdleRestore,
};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

impl Spaces {
    /// Includes completion and PR cleanup. Read fresh on each call.
    pub async fn keep_reason(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<Retention>> {
        if self.task(id).await?.is_some() {
            return Ok(Some(Retention::Task));
        }
        if self.has_holds(id).await? {
            return Ok(Some(Retention::Held));
        }
        if self.waiting_threads(daemon, id).await? > 0 {
            return Ok(Some(Retention::WaitingThread));
        }
        if daemon.coordination().has_pending_pull_proposal(id).await? {
            return Ok(Some(Retention::PrProposal));
        }
        if daemon.coordination().has_pending_push(id).await? {
            return Ok(Some(Retention::PushRequest));
        }
        if self.chat_runs_in(id).await? {
            return Ok(Some(Retention::ChatRunning));
        }
        if self.converting(id).await? {
            return Ok(Some(Retention::Converting));
        }
        if daemon.merges().awaits_merge_runs(id).await? {
            return Ok(Some(Retention::MergeRuns));
        }
        let waits = daemon.queue().has_queued_launch(id).await?;
        Ok(waits.then_some(Retention::QueuedAgent))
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

    /// Assignment state whose own cleanup path decides removal: a completed
    /// ancestor's or the space's own completion, or a PR or issue it
    /// watches.
    async fn assignment_reason(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<CleanupReason>> {
        if let Some(ancestor) = self.completed_ancestor(id).await? {
            return Ok(Some(CleanupReason::AncestorCompleted {
                workspace: ancestor.name,
            }));
        }
        if daemon.links().pr_registration(id).await?.is_some() {
            return Ok(Some(CleanupReason::PrWatch));
        }
        if let Some(completion) = self.completion(id).await? {
            return Ok(Some(CleanupReason::Completed {
                integrated: completion.integrated,
            }));
        }
        if !daemon.links().issue_registrations(id).await?.is_empty() {
            return Ok(Some(CleanupReason::Issue));
        }
        Ok(None)
    }

    /// The agent, once what Shoal records leaves the space to `rule`, or the
    /// first reason it does not: what keeps it, its agent running, and for
    /// idle cleanup a saved agent, assignment state and a coordinator
    /// working there. `cancelled` are the restores a removal stopped.
    async fn recorded_candidate(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        rule: Rule,
        cancelled: &[IdleRestore],
    ) -> Result<Result<SpaceAgent, CleanupReason>> {
        let id = &space.id;
        if let Some(retention) = self.keep_reason(daemon, id).await? {
            return Ok(Err(retention.into()));
        }
        let agent = self.space_agent(daemon, space, cancelled).await?;
        match agent.state {
            AgentState::Running => return Ok(Err(CleanupReason::AgentRunning)),
            AgentState::Saved if rule == Rule::Idle => return Ok(Err(CleanupReason::Recovering)),
            AgentState::Saved | AgentState::Stopped => {}
        }
        // Merged cleanup reads the merge from Git, which can show it before
        // the poll that starts the lookup of its runs.
        if rule == Rule::Merged && daemon.merges().merged_unseen(id).await? {
            return Ok(Err(CleanupReason::MergeRuns));
        }
        if rule == Rule::Idle {
            if let Some(reason) = self.assignment_reason(daemon, id).await? {
                return Ok(Err(reason));
            }
            if self.coordinator_runs(daemon, id).await? {
                return Ok(Err(CleanupReason::ParentAgentRunning));
            }
        }
        Ok(Ok(agent))
    }

    /// Checks what Shoal records first, then the worktree, whose processes
    /// are read from `users`.
    async fn idle_signals(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        cancelled: &[IdleRestore],
        users: &process::DirectoryUsers,
    ) -> Result<Result<u64, CleanupReason>> {
        let agent = match self
            .recorded_candidate(daemon, space, Rule::Idle, cancelled)
            .await?
        {
            Ok(agent) => agent,
            Err(reason) => return Ok(Err(reason)),
        };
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
        Ok(Ok(self.signals_of(space, agent, head.as_deref())))
    }

    /// A candidate is one that assignment state does not keep, with no space
    /// below it, since its removal would take their work too, and a
    /// worktree merged into the default branch and unused. Processes are
    /// read from `users`.
    async fn merged_signals(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        cancelled: &[IdleRestore],
        users: &process::DirectoryUsers,
    ) -> Result<Option<u64>> {
        let Ok(agent) = self
            .recorded_candidate(daemon, space, Rule::Merged, cancelled)
            .await?
        else {
            return Ok(None);
        };
        if self.has_spaces_below(daemon, &space.id).await? {
            return Ok(None);
        }
        let head = match space.to_workspace() {
            Some(workspace) => match self
                .merged_worktree(daemon, workspace, cancelled, users)
                .await?
            {
                Some(head) => Some(head),
                None => return Ok(None),
            },
            None => None,
        };
        Ok(Some(self.signals_of(space, agent, head.as_deref())))
    }

    /// Compared on every pass, so a restore and a new stop between two
    /// passes start over.
    fn signals_of(&self, space: &Space, agent: SpaceAgent, head: Option<&str>) -> u64 {
        signals(self.usage.activity(&space.id), agent.stopped_at, head)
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
                .idle_signals(daemon, space, cancelled, users)
                .await?
                .ok()),
            Rule::Merged => self.merged_signals(daemon, space, cancelled, users).await,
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

    /// Processes in the worktree are read from `users`.
    pub async fn idle_candidacy(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        users: &process::DirectoryUsers,
    ) -> Result<Result<Snapshot, CleanupReason>> {
        let signals = match self.idle_signals(daemon, space, &[], users).await? {
            Ok(signals) => signals,
            Err(reason) => return Ok(Err(reason)),
        };
        Ok(Ok(Snapshot {
            rule: Rule::Idle,
            signals,
            tree: self.tree_of(space).await?.fingerprint,
        }))
    }

    /// `None` when what Shoal records, or the worktree's commands, leases or
    /// a process `users` finds there, keeps it. The worktree's Git state and
    /// files are left to the full inspections when the timer starts and
    /// when it expires, which fail or differ after any change to them.
    pub async fn idle_timer_signals(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        users: &process::DirectoryUsers,
    ) -> Result<Option<u64>> {
        let Ok(agent) = self
            .recorded_candidate(daemon, space, Rule::Idle, &[])
            .await?
        else {
            return Ok(None);
        };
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
        Ok(Some(self.signals_of(space, agent, head.as_deref())))
    }

    /// The later of its recorded activity and its agent's last stop. `None`
    /// while neither is recorded.
    pub async fn last_used(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
    ) -> Result<Option<crate::time::UnixTime>> {
        let stopped_at = self.space_agent(daemon, space, &[]).await?.stopped_at;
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
        if let Err(reason) = self.idle_signals(daemon, space, &[], &users).await? {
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
