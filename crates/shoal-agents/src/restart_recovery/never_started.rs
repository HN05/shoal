//! The wrapper is provably gone once its PID is free or taken by a process of
//! another birth.
use anyhow::Result;

use super::{Pending, Waiting};
use crate::Agents;
use crate::daemon::Daemon;
use crate::follow_ups::FollowUps;
use crate::log;
use crate::model::Execution;
use crate::model::Space;
use crate::process::execution::Processes;
use crate::process::identity as process;
use crate::process::identity::Identity;
use shoal_ids::execution_ids::ExecutionId;

pub struct Unstarted {
    space: Space,
    execution: Execution,
    wrapper: Identity,
}

#[derive(Debug, PartialEq)]
enum Outcome {
    /// The wrapper may yet reattach or report its exit.
    Waiting,
    Gone,
    Unresolved,
}

impl Unstarted {
    /// A command whose child exited before its identity was read still leaves
    /// its group.
    pub fn of(space: Space, execution: Execution) -> Option<Self> {
        if execution.child.is_some() || execution.group_id.is_some() {
            return None;
        }
        Some(Self {
            space,
            wrapper: execution.wrapper.clone()?,
            execution,
        })
    }

    pub fn id(&self) -> ExecutionId {
        self.execution.id.clone()
    }
}

fn assess(processes: &Processes) -> Outcome {
    if processes.wrapper.is_some() {
        Outcome::Waiting
    } else if processes.command_stopped() {
        Outcome::Gone
    } else {
        Outcome::Unresolved
    }
}

impl Agents {
    pub async fn reconcile_unstarted(
        &self,
        daemon: &dyn Daemon,
        unstarted: Unstarted,
        scan: &process::Scan,
        pending: &mut Pending,
    ) -> Result<()> {
        let inspected =
            (self.inspect_unknown(daemon, &unstarted.space, &unstarted.execution, scan)).await;
        let outcome = match inspected {
            Ok(processes) => assess(&processes),
            Err(error) => {
                let id = &unstarted.execution.id;
                log!("execution {id} stays unknown: process inspection failed: {error:#}");
                Outcome::Unresolved
            }
        };
        match outcome {
            Outcome::Waiting => pending.waiting.push(Waiting {
                execution: unstarted.execution.id,
                wrapper: unstarted.wrapper,
            }),
            Outcome::Unresolved => pending.unresolved = true,
            Outcome::Gone => self.forget_unstarted(daemon, &unstarted).await?,
        }
        Ok(())
    }

    async fn forget_unstarted(&self, daemon: &dyn Daemon, unstarted: &Unstarted) -> Result<()> {
        self.forget_execution(daemon, &unstarted.execution.id)
            .await?;
        log!(
            "forgot execution {} in {}, which never started its command",
            unstarted.execution.id,
            &unstarted.space.name
        );
        self.follow_up(daemon, FollowUps::wake_queue()).await;
        Ok(())
    }
}
