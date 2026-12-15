use anyhow::Result;
use shoal_protocol::{progress::Progress, space_names::SpaceSelector, status::SpaceDetail};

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

    pub(crate) async fn label_status_blockers(&self, detail: &mut SpaceDetail) {
        let id = detail.id().clone();
        let progress = match detail {
            SpaceDetail::Workspace(detail) => &mut detail.workspace.progress,
            SpaceDetail::Chat { chat } => &mut chat.progress,
        };
        self.agents
            .label_removed_blockers(self, &id, progress)
            .await;
    }
}
