//! The daemon's answers to [`WatchMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::callers::reach::{Need, Reading};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::entities::Page;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::view_rows::Layout;
use shoal_protocol::watches::SavedWatch;
use shoal_selectors::Path;

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
    watching::{self, Watched},
};
use crate::protocol::{Body, WatchMethod};

pub(in crate::daemon) async fn handle(
    manager: &Arc<Manager>,
    method: WatchMethod,
    caller: &Caller,
) -> Result<Answer> {
    let (daemon, watches) = (Watched(manager.clone()), &manager.watches);
    Ok(Answer::Body(Body::SavedWatches(match method {
        WatchMethod::ListWatches { space } => {
            let owner = match space {
                Some(space) => Some(manager.spaces.select_space_id(&space).await?),
                None => caller.space_id.clone().unless_root(),
            };
            watches.list(&daemon, owner.as_ref()).await
        }
        WatchMethod::SaveWatches { space, paths, on } => {
            let owner = owner(manager, caller, space).await?;
            let paths = readable(manager, &owner, &paths).await?;
            let saved = watches.save(&daemon, &owner, paths, &on).await?;
            let listed = watches.list(&daemon, Some(&owner)).await;
            (listed.into_iter())
                .filter(|watch: &SavedWatch| saved.contains(&watch.id))
                .collect()
        }
        WatchMethod::EndWatches { space, paths } => {
            let owner = owner(manager, caller, space).await?;
            let paths = whole(manager, &owner, &paths).await?;
            watches.end(&daemon, &owner, &paths).await?
        }
    })))
}

async fn owner(
    manager: &Manager,
    caller: &Caller,
    space: Option<SpaceSelector>,
) -> Result<SpaceId> {
    match space {
        Some(space) => manager.spaces.select_space_id(&space).await,
        None => Ok(caller.space_id.clone()),
    }
}

async fn whole(manager: &Manager, owner: &SpaceId, paths: &[Path]) -> Result<Vec<Path>> {
    let context = owner.clone().unless_root();
    shoal_resolver::whole_paths(manager, context.as_ref(), paths).await
}

/// `paths` in full, once the space `owner` could read each: a path that
/// names one entity it does not read is refused, and a set may be empty.
async fn readable(manager: &Manager, owner: &SpaceId, paths: &[Path]) -> Result<Vec<Path>> {
    let paths = whole(manager, owner, paths).await?;
    let reader = watching::reader(owner);
    let page = Page {
        limit: Some(1),
        after: None,
    };
    for path in &paths {
        let viewing = shoal_resolver::Viewing {
            paths: std::slice::from_ref(path),
            layout: Layout::Summary,
            page: &page,
        };
        shoal_resolver::view_rows(manager, &reader, None, viewing).await?;
    }
    Ok(paths)
}

impl Checked for WatchMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::SaveWatches { .. } | Self::EndWatches { .. } | Self::ListWatches { .. } => {
                Some(TargetCheck::Space)
            }
        }
    }
}

impl Scoped for WatchMethod {
    async fn scope(&mut self, _: &Manager, caller: &Caller) -> Result<Option<&mut SpaceSelector>> {
        let space = self.space_mut();
        Ok(Some(space.get_or_insert_with(|| {
            SpaceSelector::id(&caller.space_id)
        })))
    }

    fn need(&self) -> Need {
        match self {
            Self::ListWatches { .. } => Need::ReadControlled(Reading::Only),
            Self::SaveWatches { .. } | Self::EndWatches { .. } => Need::Control,
        }
    }
}
