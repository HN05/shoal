//! The daemon's answers to [`LaunchMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use anyhow::Result;

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{Body, LaunchMethod};
use shoal_protocol::{
    launches::{LaunchSource, SpaceChoice},
    space_names::SpaceSelector,
};

pub(super) async fn handle(
    manager: &std::sync::Arc<Manager>,
    method: LaunchMethod,
    caller: &Caller,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        LaunchMethod::Launch { launch } => {
            // What a client sends is a start it made itself.
            let source = LaunchSource::Manual;
            Body::Launched(
                manager
                    .spaces
                    .launch(&manager.daemon(), *launch, source, caller)
                    .await?,
            )
        }
        LaunchMethod::Settle { launch, dialogue } => Body::Settling(
            manager
                .spaces
                .settle_launch(&**manager, *launch, &dialogue, caller)
                .await?,
        ),
        LaunchMethod::CheckLaunch { launch } => Body::CheckedLaunch(
            manager
                .spaces
                .check_launch(&**manager, *launch, caller)
                .await?,
        ),
        LaunchMethod::CheckCreation { launch } => Body::CheckedLaunch(
            manager
                .spaces
                .check_creation_launch(&**manager, *launch, caller)
                .await?,
        ),
        LaunchMethod::LaunchModes { launch } => Body::LaunchModes(
            manager
                .spaces
                .requested_launch_modes(&**manager, &launch, caller)
                .await?,
        ),
        LaunchMethod::LabelledMode { launch } => Body::LabelledMode(
            manager
                .spaces
                .launch_labelled_mode(&**manager, *launch, caller)
                .await?,
        ),
        LaunchMethod::TakeParentRepository { launch } => {
            manager
                .spaces
                .take_launch_parent_repository(&**manager, *launch, caller)
                .await?;
            Body::Ok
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
            | Self::CheckLaunch { .. }
            | Self::CheckCreation { .. }
            | Self::LaunchModes { .. }
            | Self::LabelledMode { .. }
            | Self::TakeParentRepository { .. }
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
            // which the launch puts below its own space or one below it; a
            // check confines them as the start does.
            LaunchMethod::Launch { launch }
            | LaunchMethod::Settle { launch, .. }
            | LaunchMethod::CheckLaunch { launch }
            | LaunchMethod::CheckCreation { launch } => {
                manager.spaces.select_launch_spaces(manager, launch).await?;
                match &mut launch.in_workspace {
                    Some(SpaceChoice::Space(workspace)) => Some(workspace),
                    _ => None,
                }
            }
            // Registering the parent's repository checks the parent against
            // the caller's scope first.
            LaunchMethod::LaunchModes { .. }
            | LaunchMethod::LabelledMode { .. }
            | LaunchMethod::TakeParentRepository { .. } => None,
            LaunchMethod::ReceiveSession { .. } => {
                anyhow::ensure!(
                    caller.vouched.is_some(),
                    "only a start from another joined machine carries a session here"
                );
                None
            }
        })
    }
}
