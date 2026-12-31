use anyhow::Result;
use shoal_protocol::{model::Space, progress::Progress, space_names::SpaceSelector};

use crate::daemon::Manager;

impl Manager {
    pub(crate) async fn visible_progress(
        &self,
        selector: &SpaceSelector,
    ) -> Result<Option<Progress>> {
        let mut space = self.spaces.space(selector).await?;
        self.agents
            .label_removed_blockers(self, &space.id, &mut space.progress)
            .await;
        Ok(space.progress)
    }

    pub(crate) async fn label_status_blockers(&self, space: &mut Space) {
        self.agents
            .label_removed_blockers(self, &space.id, &mut space.progress)
            .await;
    }
}
