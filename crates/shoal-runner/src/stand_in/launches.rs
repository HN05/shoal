//! Launches that open a space whose agent runs, assigned the issue the
//! launch names, which the fixture records.
use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_forge_types::items::reference::ItemInput;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::launches::{Launch, LaunchSource};

use super::Recorded;
use crate::daemon::Launches;

impl Launches for Recorded {
    fn launch(
        self: Arc<Self>,
        launch: Launch,
        _: LaunchSource,
    ) -> BoxFuture<'static, Result<SpaceId>> {
        Box::pin(async move {
            let space = SpaceId::generate();
            // The space links the issue its launch names by URL as assigned.
            let named = launch.issue.as_ref().and_then(|issue| issue.named());
            if let Some(ItemInput::Url(issue)) = named {
                self.assigned.lock().unwrap().insert(issue.clone());
            }
            self.launched.lock().unwrap().push((space.clone(), launch));
            self.run_agent(&space);
            Ok(space)
        })
    }
}
