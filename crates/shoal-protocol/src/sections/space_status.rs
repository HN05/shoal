use crate::config::modes::ModeName;
use crate::model::{Execution, RepositoryPart, Space};
use crate::status::{SpaceDetail, SpaceStatus};
use crate::transcripts::SpaceSessions;

use super::{Cleanup, Content, Leases, RunningJob, Sessions, SpaceUsage, StepBlocker};

impl Content {
    /// The sections a space's status holds, with its agents' and commands'
    /// `executions` and the `sessions` its agents reported: its progress,
    /// blockers, leases, sessions, usage, permissions and cleanup.
    pub fn of_status(
        status: SpaceStatus,
        executions: Vec<Execution>,
        sessions: SpaceSessions,
    ) -> Vec<Self> {
        let (progress, holds, mut agent) = match &status.space {
            SpaceDetail::Workspace(worktree) => (
                worktree.workspace.progress.clone(),
                worktree.workspace.holds.clone(),
                agent_of(&worktree.workspace, worktree.workspace.mode.clone()),
            ),
            SpaceDetail::Chat { chat } => (
                chat.progress.clone(),
                chat.holds.clone(),
                agent_of(chat, Some(chat.agent_mode())),
            ),
        };
        agent.queued = status.queued_agent;
        agent.turn_retry = status.turn_retry;
        agent.proxy_retry = status.proxy_retry;
        agent.sessions = sessions;
        let blockers = (progress.iter())
            .flat_map(|progress| progress.all_blockers())
            .map(|(step, blocker)| StepBlocker {
                step: step.map(|step| step.name.clone()),
                blocker: blocker.clone(),
            })
            .collect();
        let mut leases = Leases {
            holds,
            ..Leases::default()
        };
        let mut usage = SpaceUsage {
            executions,
            tokens: status.tokens,
            jobs: (status.jobs.into_iter())
                .map(|workspace| RunningJob {
                    name: workspace.name,
                    job: workspace.repository.worktree.job,
                    usage: workspace.repository.worktree.usage,
                })
                .collect(),
            waiting_jobs: status.waiting_jobs,
            ..SpaceUsage::default()
        };
        let mut cleanup_error = None;
        if let SpaceDetail::Workspace(worktree) = status.space {
            let worktree = *worktree;
            leases.ports = worktree.ports;
            leases.resources = worktree.resources;
            leases.simulators = worktree.simulators;
            leases.containers = worktree.containers;
            usage.leftovers = worktree.leftovers;
            usage.leftover_count = worktree.leftover_count;
            cleanup_error = worktree.cleanup_error;
        }
        vec![
            Self::Progress { progress },
            Self::Blocker { blockers },
            Self::Lease(Box::new(leases)),
            Self::Session(Box::new(agent)),
            Self::Usage(Box::new(usage)),
            Self::Permission {
                permissions: status.permissions,
                error: status.permissions_error,
            },
            Self::Cleanup(Box::new(Cleanup {
                reason: status.cleanup_reason,
                at: status.cleanup_at,
                completion: status.completion,
                pr_watch: status.pr_cleanup,
                error: cleanup_error,
            })),
        ]
    }
}

/// How the agent of `space`, which runs in `mode`, runs now.
fn agent_of<R: RepositoryPart>(space: &Space<R>, mode: Option<ModeName>) -> Sessions {
    let turn = space.space_state.agent.turn();
    let asleep = (space.asleep.clone()).filter(|_| space.space_state.agent.asleep());
    Sessions {
        agent: space.agent.clone(),
        mode,
        turn,
        prompt_cache_expires_at: (turn.and(space.agent_state))
            .and_then(|status| status.prompt_cache_expires_at),
        sleep: space.sleep,
        wake_at: space.wake_at,
        asleep,
        restart: space.restart.clone(),
        ..Sessions::default()
    }
}
