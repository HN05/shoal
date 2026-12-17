use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use shoal_daemon_base::callers::reach::{Answer, Need, Placement, Question, Reach};
use shoal_ids::space_ids::SpaceId;

use super::Caller;
use shoal_daemon_base::callers::Requester;

impl Coordination {
    pub async fn reach(&self, daemon: &dyn Daemon, caller: &Caller, need: Need) -> Result<Reach> {
        let question = need.question();
        let mut reach = Reach {
            need,
            own: caller.space_id.clone(),
            root: self.reach_root(daemon, caller, question).await?,
            granted: Vec::new(),
            within: None,
            read_worktrees: Vec::new(),
            confined: !caller.controls_every_space(),
        };
        if reach.every_space() {
            return Ok(reach);
        }
        reach.granted = caller.granted_roots(question).cloned().collect();
        reach.within = Some(self.within_roots(daemon, &reach).await?);
        if need.reads() {
            reach.read_worktrees = daemon.spaces().read_spaces(&caller.space_id).await?;
        }
        Ok(reach)
    }

    async fn reach_root(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        question: Question,
    ) -> Result<Option<SpaceId>> {
        let root = Placement::of_root(caller.granted.as_ref());
        // A grant takes the spaces whatever the caller's permissions, which
        // its space need not still hold.
        if root.within(question) {
            return Ok(None);
        }
        let stances = self.stances(daemon, caller).await?;
        let everywhere = stances.answer(question, root) == Answer::Yes;
        Ok((!everywhere).then(|| caller.space_id.clone()))
    }

    async fn within_roots(&self, daemon: &dyn Daemon, reach: &Reach) -> Result<Vec<SpaceId>> {
        let mut within = Vec::new();
        for root in reach.roots().into_iter().flatten() {
            within.extend(self.subtree(root).await?);
            for below in daemon.hub().reached_through_elsewhere(root).await {
                within.extend(self.subtree(&below).await?);
            }
        }
        Ok(within)
    }
}
