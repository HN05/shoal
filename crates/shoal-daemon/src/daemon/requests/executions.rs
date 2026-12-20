//! The daemon's answers to [`ExecutionMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use shoal_daemon_base::callers::reach::{Need, Reading};
use std::sync::Arc;

use anyhow::{Result, ensure};

use super::super::{
    Manager,
    answer::Answer,
    execution_connection,
    executions::ExecutionKind,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{Body, ExecutionMethod};
use shoal_protocol::space_names::SpaceSelector;

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: ExecutionMethod,
    caller: &Caller,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        ExecutionMethod::Execute {
            space,
            worktree,
            wrapper,
            kind,
            agent,
            model,
            mode,
            narrowing,
            new_session,
            recover,
            source,
            job,
            jobserver,
            shoal_run,
            publish,
            reattach,
            queue_entry,
            demo,
            origin,
            merge,
        } => {
            // A restore the user runs in their own terminal is their
            // interaction with its agent, as one they queue is.
            if recover && source == Some(shoal_protocol::launches::LaunchSource::Manual) {
                manager
                    .agents
                    .record_user_interaction(&**manager, caller, &space)
                    .await;
            }
            let manager = manager.clone();
            let context = execution_connection::ExecutionContext {
                space,
                worktree,
                wrapper,
                kind,
                agent: agent.map(|name| shoal_protocol::executions::TrackedAgent {
                    name,
                    model,
                    mode: mode.unwrap_or(crate::config::modes::ModeName::DEFAULT),
                    narrowing,
                    new_session,
                }),
                recover,
                reattach,
                job,
                jobserver,
                shoal_run,
                publish,
                queue_entry,
                demo: demo.map(|demo| *demo),
                origin: origin.map(|origin| *origin),
                merge: merge.map(|merge| *merge),
                caller: caller.clone(),
            };
            return Ok(Answer::connection(move |stream, request_id, guard| {
                execution_connection::execute(
                    stream,
                    request_id,
                    manager.agents.clone(),
                    manager,
                    context,
                    guard,
                )
            }));
        }
        ExecutionMethod::CheckMerge => {
            require_kind(caller, ExecutionKind::Merge, "merge execution required")?;
            Body::Ok
        }
        ExecutionMethod::CheckUnmerge => {
            require_kind(caller, ExecutionKind::Unmerge, "unmerge execution required")?;
            Body::Ok
        }
        ExecutionMethod::SessionSignalled { signal } => {
            (manager.runner)
                .cancel_job_for_signal(caller, signal)
                .await?;
            Body::Ok
        }
    }))
}

impl Checked for ExecutionMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            // Its registration checks the worktree the space reaches, which
            // need not be one the space works in.
            Self::Execute {
                worktree: Some(_), ..
            } => Some(TargetCheck::Space),
            Self::Execute { kind, job, .. } => Some(match kind {
                ExecutionKind::Setup => TargetCheck::SetupWorkspace,
                ExecutionKind::Command if *job => TargetCheck::JobSpace,
                ExecutionKind::Command | ExecutionKind::Merge | ExecutionKind::Unmerge => {
                    TargetCheck::AwaitedReadySpace
                }
            }),
            Self::CheckMerge | Self::CheckUnmerge | Self::SessionSignalled { .. } => None,
        }
    }
}

impl Scoped for ExecutionMethod {
    async fn scope(
        &mut self,
        _manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            ExecutionMethod::CheckMerge => {
                require_kind(
                    caller,
                    ExecutionKind::Merge,
                    "only an authorized merge execution may run the merge worker",
                )?;
                None
            }
            ExecutionMethod::CheckUnmerge => {
                require_kind(
                    caller,
                    ExecutionKind::Unmerge,
                    "only an authorized unmerge execution may run the unmerge worker",
                )?;
                None
            }
            // The caller reports its own execution's session.
            ExecutionMethod::SessionSignalled { .. } => None,
            ExecutionMethod::Execute {
                space,
                kind: ExecutionKind::Command | ExecutionKind::Merge | ExecutionKind::Unmerge,
                ..
            } => Some(space),
            ExecutionMethod::Execute {
                space,
                kind: ExecutionKind::Setup,
                ..
            } => {
                refuse_nested_setup(caller)?;
                Some(space)
            }
        })
    }

    fn need(&self) -> Need {
        match self {
            ExecutionMethod::CheckMerge | ExecutionMethod::CheckUnmerge => {
                Need::ReadControlled(Reading::Recording)
            }
            ExecutionMethod::Execute { .. } | ExecutionMethod::SessionSignalled { .. } => {
                Need::Control
            }
        }
    }
}

/// Refuse a caller other than an execution of `kind`; `refusal` says why.
fn require_kind(caller: &Caller, kind: ExecutionKind, refusal: &str) -> Result<()> {
    ensure!(caller.kind() == Some(kind), "{refusal}");
    Ok(())
}

/// Refuse a setup command running setup.
fn refuse_nested_setup(caller: &Caller) -> Result<()> {
    ensure!(
        caller.kind() != Some(ExecutionKind::Setup),
        "a setup command cannot recursively run setup"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
