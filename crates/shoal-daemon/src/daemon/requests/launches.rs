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
use shoal_spaces::launches::source::start_source;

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
            Self::Launch { .. }
            | Self::Settle { .. }
            | Self::LaunchModes { .. }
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
            // Every space outside the scope is refused together first, so that
            // the command asks to reach them all at once.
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
            LaunchMethod::LaunchModes { .. } => Need::ReadControlled(Reading::Recording),
            LaunchMethod::Settle { .. }
            | LaunchMethod::Launch { .. }
            | LaunchMethod::ReceiveSession { .. } => Need::Control,
        }
    }
}

#[cfg(test)]
mod tests;
