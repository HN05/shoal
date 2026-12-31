use crate::model::{Execution, Space, chat_mode};
use crate::status::SpaceStatus;
use crate::transcripts::SpaceSessions;

use super::{Cleanup, Content, RunningJob, Sessions, SpaceUsage, StepBlocker};

impl Content {
    /// The sections a space's status holds, with its agents' and commands'
    /// `executions` and the `sessions` its agents reported: its progress,
    /// blockers, sessions, usage, permissions and cleanup.
    pub fn of_status(
        status: SpaceStatus,
        executions: Vec<Execution>,
        sessions: SpaceSessions,
    ) -> Vec<Self> {
        let progress = status.space.progress.clone();
        let mut agent = agent_of(&status.space);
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
        let mut usage = SpaceUsage {
            executions,
            tokens: status.tokens,
            jobs: (status.jobs.into_iter())
                .map(|space| RunningJob {
                    name: space.name,
                    job: space.job,
                    usage: space.usage,
                })
                .collect(),
            waiting_jobs: status.waiting_jobs,
            ..SpaceUsage::default()
        };
        if let Some(worktree) = status.worktree {
            let worktree = *worktree;
            usage.leftovers = worktree.leftovers;
            usage.leftover_count = worktree.leftover_count;
        }
        vec![
            Self::Progress { progress },
            Self::Blockers { blockers },
            Self::Sessions(Box::new(agent)),
            Self::Usage(Box::new(usage)),
            Self::Permissions {
                permissions: status.permissions,
                error: status.permissions_error,
            },
            Self::Cleanup(Box::new(Cleanup {
                reason: status.cleanup_reason,
                at: status.cleanup_at,
                completion: status.completion,
                pr_watch: status.pr_cleanup,
                error: status.cleanup_error,
            })),
        ]
    }
}

/// How the agent of `space` runs now.
fn agent_of(space: &Space) -> Sessions {
    let unrecorded = || space.worktree().is_none().then(chat_mode);
    let turn = space.space_state.agent.turn();
    let asleep = (space.asleep.clone()).filter(|_| space.space_state.agent.asleep());
    Sessions {
        agent: space.agent.clone(),
        mode: space.mode.clone().or_else(unrecorded),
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
