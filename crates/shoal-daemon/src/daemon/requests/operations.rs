//! The daemon's answers to [`OperationMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use shoal_protocol::scope_tokens::ScopeToken;
use std::sync::Arc;

use anyhow::Result;
use tokio::net::UnixStream;

use super::super::{
    Manager,
    answer::{Answer, OperationGuard},
    moves::MoveStart,
    scope::{Caller, Need, Scoped, confine_target},
    starts::{Child, Opening, Preparing},
    target_checks::{Checked, TargetCheck},
    workspace::NewWorkspace,
};
use crate::protocol::{
    Body, ErrorCode, OperationMethod, Response,
    operations::{OperationSpec, Started},
};
use shoal_daemon_base::operations::Entry;
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::operations::OperationId;

pub(in crate::daemon) mod entries;

/// Whether `method` starts a workspace or an operation, whose worker an
/// exit would cut off, which an exit that waits for work in progress holds
/// back.
fn starts_work(method: &OperationMethod) -> bool {
    match method {
        OperationMethod::StartOperation { .. }
        | OperationMethod::StartMove { .. }
        | OperationMethod::StartRevert { .. }
        | OperationMethod::StartPullOpening { .. }
        | OperationMethod::StartWorkspace { .. }
        | OperationMethod::StartCreation { .. }
        | OperationMethod::StartChild { .. } => true,
        OperationMethod::FollowOperation { .. }
        | OperationMethod::CancelOperation { .. }
        | OperationMethod::ReportProgress { .. }
        | OperationMethod::StepRevert { .. }
        | OperationMethod::StepPullOpening { .. }
        | OperationMethod::StepApprovedPush { .. }
        | OperationMethod::StepPreparation { .. }
        | OperationMethod::StepMerge { .. }
        | OperationMethod::StepUnmerge { .. } => false,
    }
}

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: OperationMethod,
    caller: &Caller,
    scope: Option<&ScopeToken>,
) -> Result<Answer> {
    if starts_work(&method) {
        manager.gates.admit()?;
    }
    Ok(Answer::Body(match method {
        OperationMethod::StartOperation { spec, env } => {
            manager.spaces.admit_explicit_preparation(&spec).await?;
            Body::OperationStarted(Started {
                id: manager
                    .spaces
                    .start_operation(&manager.daemon(), spec, env, caller)
                    .await?,
            })
        }
        OperationMethod::FollowOperation { operation, after } => {
            let entry = entries::named_operation(manager, &operation, caller).await?;
            // Another machine's follow is checked there as it goes, its
            // token here standing for its caller only while it starts.
            let scope = scope.filter(|token| manager.hub.vouched_caller(token).is_none());
            let follower = Follower {
                manager: manager.clone(),
                scope: scope.cloned(),
            };
            return Ok(Answer::connection(move |stream, request_id, guard| {
                follower.follow(stream, request_id, (entry, Body::Ok), after, guard)
            }));
        }
        OperationMethod::StartMove { order, env } => {
            let id = match manager
                .spaces
                .start_move(&**manager, *order, env, caller)
                .await?
            {
                MoveStart::Started(id) => id,
                MoveStart::AfterTurn(deferred) => {
                    return Ok(Answer::Body(Body::MoveAfterTurn(deferred)));
                }
            };
            let entry = entries::operation(manager, &id, caller).await?;
            // Another machine's move is followed there as it goes, its
            // token here standing for its caller only while it starts.
            let scope = scope.filter(|token| manager.hub.vouched_caller(token).is_none());
            let follower = Follower {
                manager: manager.clone(),
                scope: scope.cloned(),
            };
            let started = Body::OperationStarted(Started { id });
            return Ok(Answer::connection(move |stream, request_id, guard| {
                follower.follow(stream, request_id, (entry, started), 0, guard)
            }));
        }
        OperationMethod::StartWorkspace {
            repository,
            start,
            base,
            path,
            git_profile,
            parent,
            id,
            options,
            issue,
            claim,
            pr,
            agent,
            waiting,
            blockers,
            env,
            queue_entry,
        } => {
            if let Some(id) = &id {
                manager.spaces.refuse_taken_id(id).await?;
            }
            let opening = Opening {
                start,
                base,
                new: NewWorkspace {
                    git_profile: git_profile.as_deref(),
                    path,
                    options,
                    id,
                    ..Default::default()
                },
                parent: manager
                    .spaces
                    .parent_space_id(&**manager, parent.as_ref())
                    .await?,
            };
            let preparing = Preparing {
                issue,
                claim,
                pr,
                agent,
                waiting,
                queue_entry,
                blockers: blockers.into(),
                unfollowed: false,
                env,
            };
            Body::WorkspaceStarted(
                manager
                    .spaces
                    .start_workspace(&manager.daemon(), repository, opening, preparing, caller)
                    .await?,
            )
        }
        OperationMethod::StartCreation { launch, below, env } => Body::WorkspaceStarted(
            manager
                .spaces
                .create_placed_workspace(&manager.daemon(), *launch, (below, env), caller)
                .await?,
        ),
        OperationMethod::StartChild {
            parent,
            name,
            copy,
            base,
            options,
            issue,
            claim,
            agent,
            env,
        } => {
            let split = Child {
                name,
                copy,
                base,
                options,
            };
            let preparing = Preparing {
                issue,
                claim,
                pr: None,
                agent,
                waiting: None,
                queue_entry: None,
                blockers: Default::default(),
                unfollowed: false,
                env,
            };
            Body::WorkspaceStarted(
                manager
                    .spaces
                    .start_child(&manager.daemon(), &parent, split, preparing, caller)
                    .await?,
            )
        }
        OperationMethod::CancelOperation { operation } => {
            let entry = entries::named_operation(manager, &operation, caller).await?;
            // Recorded first, so the end the interrupt brings finds the
            // conversion, the revert, the PR opening, the approved push, the
            // preparation, the merge or the unmerge cancelled. A revert or an
            // opening whose PR opens, a push its remote accepted, a preparation
            // whose agent is queued, a merge the default branch holds and an
            // unmerge whose default branch moves finish, so their workers go on.
            let revert = (manager.links).cancel_revert(&operation.id).await?;
            let opening = (manager.links).cancel_pull_opening(&operation.id).await?;
            let push = (manager.links).cancel_approved_push(&operation.id).await?;
            (manager.spaces)
                .cancel_conversion_waiting_on(&**manager, &entry.workspace, &operation.id)
                .await?;
            let preparation = manager.spaces.cancel_preparation(&operation.id).await?;
            let merge = manager.spaces.cancel_merge(&operation.id).await?;
            let unmerge = manager.spaces.cancel_unmerge(&operation.id).await?;
            let recorded = revert.or(opening).or(push).or(preparation);
            if recorded.or(merge).or(unmerge) != Some(false) {
                entry.interrupt();
            }
            Body::Ok
        }
        OperationMethod::StartRevert {
            space,
            pr,
            options,
            env,
        } => Body::OperationStarted(Started {
            id: (manager.links)
                .start_revert(manager.clone(), &space, (pr, options), env, caller)
                .await?,
        }),
        OperationMethod::StepRevert {
            revert,
            worker,
            event,
        } => Body::RevertAction(
            (manager.links)
                .step_revert(&**manager, OperationId::from(revert), worker, event)
                .await?,
        ),
        OperationMethod::StartPullOpening {
            workspace,
            options,
            env,
        } => Body::OperationStarted(Started {
            id: (manager.links)
                .start_pull_opening(manager.clone(), &workspace, options, env, caller)
                .await?,
        }),
        OperationMethod::StepPullOpening {
            opening,
            worker,
            event,
        } => Body::PullOpeningAction(
            (manager.links)
                .step_pull_opening(&**manager, OperationId::from(opening), worker, event)
                .await?,
        ),
        OperationMethod::StepApprovedPush {
            push,
            worker,
            event,
        } => Body::ApprovedPushAction(
            (manager.links)
                .step_approved_push(&**manager, OperationId::from(push), worker, event)
                .await?,
        ),
        OperationMethod::StepPreparation { worker, event } => {
            Body::PreparationAction(manager.spaces.step_preparation(worker, event).await?)
        }
        OperationMethod::StepUnmerge { worker } => {
            Body::UnmergeStepped(manager.spaces.step_unmerge(&**manager, &worker).await?)
        }
        OperationMethod::StepMerge { worker, event } => {
            Body::MergeAction((manager.spaces.step_merge(&**manager, worker, event)).await?)
        }
        OperationMethod::ReportProgress { id, report } => {
            entries::report(manager, &id, report, caller).await?;
            Body::Ok
        }
    }))
}

/// What the operation `spec` requires of the workspace it works in: its
/// setup's state, or for one that runs there, a ready workspace, which it
/// waits for while another lifecycle operation passes.
fn operation_check(spec: &OperationSpec) -> Option<TargetCheck> {
    match spec {
        // A worktree the space writes need not be the one it works in; the
        // request checks the space's access to it.
        OperationSpec::Prepare {
            worktree: Some(_), ..
        } => Some(TargetCheck::Space),
        // One that only runs the post-setup hook starts no setup there.
        OperationSpec::Prepare { steps, .. } => Some(match steps.setup {
            true => TargetCheck::SetupWorkspace,
            false => TargetCheck::Workspace,
        }),
        OperationSpec::Merge { .. } | OperationSpec::Unmerge { .. } => {
            Some(TargetCheck::AwaitedReadySpace)
        }
        OperationSpec::OpenPull { .. }
        | OperationSpec::Push { .. }
        | OperationSpec::Move { .. }
        | OperationSpec::FinishMove { .. }
        | OperationSpec::Revert { .. } => None,
    }
}

impl Checked for OperationMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::FollowOperation { .. }
            | Self::CancelOperation { .. }
            | Self::StartRevert { .. } => Some(TargetCheck::Space),
            // Opening a PR pushes through a command run, as a push does.
            Self::StartPullOpening { .. } => Some(TargetCheck::AwaitedReadySpace),
            // Its spec names its workspace, which only a picker judges.
            Self::StartOperation { spec, .. } => operation_check(spec),
            Self::StartWorkspace { .. }
            | Self::StartCreation { .. }
            | Self::StartChild { .. }
            | Self::ReportProgress { .. }
            | Self::StartMove { .. }
            | Self::StepRevert { .. }
            | Self::StepPullOpening { .. }
            | Self::StepApprovedPush { .. }
            | Self::StepPreparation { .. }
            | Self::StepMerge { .. }
            | Self::StepUnmerge { .. } => None,
        }
    }
}

/// A scoped caller starts operations in its own tree, and reaches only the
/// operations of that tree.
impl Scoped for OperationMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            OperationMethod::StartOperation { spec, .. } => spec.workspace_mut(),
            OperationMethod::StartMove { order, .. } => {
                manager
                    .spaces
                    .authorize_move(manager, caller, order)
                    .await?;
                None
            }
            // The copy's source and the parent are refused together, so
            // that the command asks to reach both at once.
            OperationMethod::StartChild { parent, copy, .. } => {
                let copied = match copy {
                    Some(copy) => {
                        (manager.coordination)
                            .copy_within(manager, caller, copy)
                            .await
                    }
                    None => Ok(()),
                };
                let placed = confine_target(manager, caller, parent, Need::Control).await;
                OutsideReach::together([copied, placed])?;
                Some(parent)
            }
            // A creation confines what it places to the caller's tree, as a
            // launch does.
            OperationMethod::StartCreation { launch, .. } => {
                manager.spaces.select_launch_spaces(manager, launch).await?;
                None
            }
            OperationMethod::StartWorkspace {
                parent,
                start,
                queue_entry,
                ..
            } => {
                manager
                    .coordination
                    .confine_workspace_start(manager, caller, parent, start)
                    .await?;
                if let Some(entry) = queue_entry {
                    manager
                        .coordination
                        .ensure_own_launch(manager, caller, entry, start)
                        .await?;
                }
                None
            }
            // One this machine runs is checked here; one named with a space
            // is that space's, wherever it runs.
            OperationMethod::FollowOperation { operation, .. }
            | OperationMethod::CancelOperation { operation } => match &mut operation.space {
                Some(space) if manager.operations.get(&operation.id).is_none() => Some(space),
                _ => {
                    entries::operation(manager, &operation.id, caller).await?;
                    None
                }
            },
            OperationMethod::ReportProgress { id, .. }
            | OperationMethod::StepRevert { worker: id, .. }
            | OperationMethod::StepPullOpening { worker: id, .. }
            | OperationMethod::StepApprovedPush { worker: id, .. }
            | OperationMethod::StepPreparation { worker: id, .. }
            | OperationMethod::StepMerge { worker: id, .. }
            | OperationMethod::StepUnmerge { worker: id } => {
                entries::authorize_worker(manager, id, caller).await?;
                None
            }
            OperationMethod::StartRevert { space, .. } => Some(space),
            OperationMethod::StartPullOpening { workspace, .. } => Some(workspace),
        })
    }

    fn need(&self) -> Need {
        Need::Control
    }
}

/// Who follows an operation: the scope token it sent, which must stay
/// valid for as long as it follows.
struct Follower {
    manager: Arc<Manager>,
    scope: Option<ScopeToken>,
}

impl Follower {
    /// Answer with `first`, then send the operation's events from the
    /// `after`th on as they come, then its end, unless the client hangs up
    /// first or its scope token is revoked. It writes only under an
    /// operation guard, so an update closes it between writes.
    async fn follow(
        self,
        mut stream: UnixStream,
        request_id: u64,
        (entry, first): (Arc<Entry>, Body),
        after: u64,
        startup: OperationGuard,
    ) -> Result<()> {
        let manager = &self.manager;
        let mut changed = entry.watch();
        crate::protocol::write(&mut stream, &Response::new(request_id, first)).await?;
        drop(startup);
        let (mut reader, mut writer) = stream.split();
        let mut next = after;
        loop {
            changed.borrow_and_update();
            // Read the events before the scope, so an event pushed after the
            // scope ended is read only by a lookup that sees it ended.
            let (events, ended) = entry.events_from(next);
            let scoped = match &self.scope {
                Some(token) => manager
                    .coordination
                    .caller(&**manager, token)
                    .await?
                    .is_some(),
                None => true,
            };
            let Some(operation) = manager.gates.try_operation() else {
                return Ok(());
            };
            if !scoped {
                let body =
                    Body::error(ErrorCode::ScopeDenied, "expired or unknown workspace scope");
                let response = Response::new(request_id, body);
                return crate::protocol::write(&mut writer, &response).await;
            }
            for event in events {
                next = event.index + 1;
                let response = Response::new(request_id, Body::OperationEvent(event));
                crate::protocol::write(&mut writer, &response).await?;
            }
            if let Some(ended) = ended {
                let response = Response::new(request_id, Body::OperationEnded(ended));
                return crate::protocol::write(&mut writer, &response).await;
            }
            drop(operation);
            let mut closed = [0u8; 1];
            tokio::select! {
                changed = changed.changed() => changed?,
                // The client never writes; a read completes only when it hangs up.
                _ = tokio::io::AsyncReadExt::read(&mut reader, &mut closed) => return Ok(()),
            }
        }
    }
}

#[cfg(test)]
mod tests;
