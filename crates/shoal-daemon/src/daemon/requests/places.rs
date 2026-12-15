//! The daemon's answers to [`PlaceMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use shoal_daemon_base::callers::reach::{Need, Question};
use std::sync::Arc;

use anyhow::Result;

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped, denied},
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{Body, PlaceMethod};
use shoal_protocol::space_names::SpaceSelector;

pub(super) async fn handle(manager: &Arc<Manager>, method: PlaceMethod) -> Result<Answer> {
    Ok(Answer::Body(match method {
        PlaceMethod::CloseOwnedPlace { workspace, place } => Body::PlaceClose(
            manager
                .agents
                .close_recorded_place(&workspace, &place)
                .await?,
        ),
        PlaceMethod::PlaceOwnership { space, place } => Body::PlaceOwnership(
            manager
                .agents
                .place_ownership(&**manager, &space, &place)
                .await?,
        ),
        PlaceMethod::OwnedPlaces => owned_places(manager).await?,
        PlaceMethod::SpacePlaces { space } => {
            Body::SpacePlaces(manager.agents.space_places(&**manager, &space).await?)
        }
        PlaceMethod::RecordOwnedPlace { workspace, origin } => {
            manager
                .agents
                .record_owned_place(&**manager, &workspace, origin)
                .await?;
            Body::Ok
        }
        PlaceMethod::WatchPlace { workspace, watch } => {
            manager
                .agents
                .watch_place(&**manager, &workspace, watch)
                .await?;
            Body::Ok
        }
        PlaceMethod::UnwatchPlace {
            workspace,
            host,
            server,
            place,
            watcher,
        } => {
            manager
                .agents
                .unwatch_place(workspace, host, server, place, watcher)
                .await?;
            Body::Ok
        }
    }))
}

/// The places Shoal created for every space.
async fn owned_places(manager: &Manager) -> Result<Body> {
    Ok(Body::OwnedPlaces(
        manager
            .agents
            .owned_places(None)
            .await?
            .into_iter()
            .map(|(space_id, origin)| crate::model::OwnedPlace { space_id, origin })
            .collect(),
    ))
}

impl Checked for PlaceMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::SpacePlaces { .. }
            | Self::RecordOwnedPlace { .. }
            | Self::PlaceOwnership { .. }
            | Self::WatchPlace { .. } => Some(TargetCheck::Space),
            Self::OwnedPlaces | Self::CloseOwnedPlace { .. } | Self::UnwatchPlace { .. } => None,
        }
    }
}

impl Scoped for PlaceMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            // The workspace may be removed already, so its ID is checked as
            // given instead of resolved.
            PlaceMethod::CloseOwnedPlace { workspace, .. }
            | PlaceMethod::UnwatchPlace { workspace, .. } => {
                let message = "workspace processes act only on the places of their own space and those below it";
                (manager.coordination)
                    .ensure_reaches_named(
                        manager,
                        caller,
                        workspace,
                        message.to_owned(),
                        Question::Control,
                    )
                    .await?;
                None
            }
            PlaceMethod::SpacePlaces { space } | PlaceMethod::PlaceOwnership { space, .. } => {
                Some(space)
            }
            PlaceMethod::RecordOwnedPlace { workspace, .. }
            | PlaceMethod::WatchPlace { workspace, .. } => Some(workspace),
            PlaceMethod::OwnedPlaces => return Err(denied()),
        })
    }

    fn need(&self) -> Need {
        Need::Control
    }
}
