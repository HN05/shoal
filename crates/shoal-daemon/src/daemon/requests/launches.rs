//! The daemon's answers to [`LaunchMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use anyhow::Result;
use shoal_daemon_base::callers::reach::{Need, Reading};

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{Body, LaunchAnswer, LaunchMethod};
use shoal_protocol::{launches::SpaceChoice, scope_tokens::ScopeToken, space_names::SpaceSelector};
use shoal_spaces::launches::{entering::Created, source::start_source};

/// `scope` is the request's scope token, which tells a request another
/// joined machine forwarded here.
pub(super) async fn handle(
    manager: &std::sync::Arc<Manager>,
    method: LaunchMethod,
    caller: &Caller,
    scope: Option<&ScopeToken>,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        LaunchMethod::Launch { launch } => {
            let from_elsewhere = super::forwarded::from_elsewhere(manager, scope);
            let source = start_source(&launch, from_elsewhere)?;
            let daemon = manager.daemon();
            let launched = manager.spaces.launch(&daemon, *launch, source, caller);
            match launched.await? {
                LaunchAnswer::Launched(launched) => Body::Launched(*launched),
                LaunchAnswer::Pooled(pooled) => Body::LaunchPooled(pooled),
            }
        }
        LaunchMethod::Settle { launch, dialogue } => Body::Settling(
            manager
                .spaces
                .settle_launch(&**manager, *launch, &dialogue, caller)
                .await?,
        ),
        LaunchMethod::LaunchModes { launch } => Body::LaunchModes(
            manager
                .spaces
                .requested_launch_modes(&**manager, &launch, caller)
                .await?,
        ),
        LaunchMethod::Entering {
            workspace,
            reused,
            launch,
            terminal,
        } => {
            let created = Created {
                workspace: &workspace,
                reused,
                launch: &launch,
                terminal: &terminal,
            };
            let entering = manager.spaces.entering(&**manager, created, caller);
            Body::Placing(entering.await?)
        }
        LaunchMethod::ReceiveSession { origin, files } => {
            let repository = match origin {
                Some(origin) => Some(
                    manager
                        .repositories
                        .register(origin.into(), None, None)
                        .await?,
                ),
                None => None,
            };
            let manager = manager.clone();
            return Ok(Answer::connection(
                move |stream, request_id, guard| async move {
                    manager
                        .spaces
                        .receive_session(&*manager, stream, request_id, (repository, files), guard)
                        .await
                },
            ));
        }
    }))
}

impl Checked for LaunchMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            // A launch the queue holds until setup is retried names a
            // workspace in any state its handler then decides on.
            Self::Launch { .. }
            | Self::Settle { .. }
            | Self::LaunchModes { .. }
            | Self::Entering { .. }
            | Self::ReceiveSession { .. } => None,
        }
    }
}

impl Scoped for LaunchMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            // A scoped caller starts agents only in its own tree, in the
            // existing workspace it names as in the new spaces it creates,
            // which the launch puts below its own space or one below it;
            // settling confines them as the start does. Every space the
            // launch names outside the scope is refused together first, so
            // that its command asks to reach them at once.
            LaunchMethod::Launch { launch } | LaunchMethod::Settle { launch, .. } => {
                (manager
                    .spaces
                    .refuse_named_outsiders(manager, launch, caller))
                .await?;
                manager.spaces.select_launch_spaces(manager, launch).await?;
                match &mut launch.in_workspace {
                    Some(SpaceChoice::Space(workspace)) => Some(workspace),
                    _ => None,
                }
            }
            LaunchMethod::LaunchModes { .. } => None,
            LaunchMethod::Entering { workspace, .. } => Some(workspace),
            LaunchMethod::ReceiveSession { .. } => {
                anyhow::ensure!(
                    caller.vouched.is_some(),
                    "only a start from another joined machine carries a session here"
                );
                None
            }
        })
    }

    fn need(&self) -> Need {
        match self {
            LaunchMethod::LaunchModes { .. } | LaunchMethod::Entering { .. } => {
                Need::ReadControlled(Reading::Recording)
            }
            LaunchMethod::Settle { .. }
            | LaunchMethod::Launch { .. }
            | LaunchMethod::ReceiveSession { .. } => Need::Control,
        }
    }
}

#[cfg(test)]
mod tests;
