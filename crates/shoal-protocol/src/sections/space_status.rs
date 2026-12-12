use crate::model::Execution;
use crate::status::{SpaceDetail, SpaceStatus};

use super::{Cleanup, Content, Leases, SpaceUsage, StepBlocker};

impl Content {
    /// The sections a space's status holds, with its agents' and commands'
    /// `executions`: its progress, blockers, leases, usage, permissions and
    /// cleanup.
    pub fn of_status(status: SpaceStatus, executions: Vec<Execution>) -> Vec<Self> {
        let (progress, holds) = match &status.space {
            SpaceDetail::Workspace(worktree) => (
                worktree.workspace.progress.clone(),
                worktree.workspace.holds.clone(),
            ),
            SpaceDetail::Chat { chat } => (chat.progress.clone(), chat.holds.clone()),
        };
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
            Self::Usage(Box::new(usage)),
            Self::Permission {
                permissions: status.permissions,
                error: status.permissions_error,
            },
            Self::Cleanup(Box::new(Cleanup {
                reason: status.cleanup_reason,
                at: status.cleanup_at,
                completion: status.completion,
                error: cleanup_error,
            })),
        ]
    }
}
