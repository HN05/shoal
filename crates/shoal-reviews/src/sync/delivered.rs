//! What the review sync delivers of a PR's activity to the workspace that
//! imports the PR's reviews, which the workspace's poll leaves out.
use shoal_forge::updates::ReviewSync;
use shoal_ids::space_ids::SpaceId;

use super::records;
use crate::{Reviews, forge::items::reference::ItemRef, import::baselines};

impl Reviews {
    /// What the sync delivers to the workspace `id` of `pull`'s activity:
    /// none until a pass in this daemon read the PR's forge threads, which
    /// name the agent account, and recorded the PR's baseline there, since
    /// the import delivers nothing before.
    pub fn synced_activity(&self, id: &SpaceId, pull: &ItemRef) -> Option<ReviewSync> {
        let agent = self.forge_agents().get(&pull.to_string()).cloned()?;
        let state = self.store.state();
        baselines::of(&state, id, pull)?;
        let linked = (records::of_pull(&state, pull).into_iter())
            .filter(|link| link.workspace_id == *id)
            .filter_map(|link| link.forge.comment())
            .collect();
        Some(ReviewSync { agent, linked })
    }

    pub(super) fn record_forge_agent(&self, pull: &ItemRef, agent: &str) {
        self.forge_agents()
            .insert(pull.to_string(), agent.to_owned());
    }

    fn forge_agents(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<String, String>> {
        (self.forge_agents.lock()).unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
