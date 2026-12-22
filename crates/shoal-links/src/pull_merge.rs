use anyhow::Result;
use shoal_daemon_base::callers::Caller;
use shoal_forge_types::items::{action::Action, link::ItemKind, reference::ItemInput};
use shoal_protocol::{links::pull_merge::PullMerge, protocol::RepoTarget};

use crate::{
    Links,
    actions::configure_merge,
    daemon::Daemon,
    merge_queue::committed::{QueueSettings, committed_settings},
    merge_review::target_repository,
    place::Access,
    target::ForgeTarget,
};

mod decide;
mod queueing;

pub(crate) use decide::queue_change;

impl Links {
    /// Merge the PR on the forge or, in a repository whose merge queue is
    /// on, add or remove the queue's label with the user's login.
    pub async fn merge_pull(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: Option<ItemInput>,
        action: Action,
        caller: &Caller,
    ) -> Result<PullMerge> {
        action.validate(ItemKind::Pr)?;
        let targeted =
            self.target_item(daemon, target, input, ItemKind::Pr, Access::Change, caller);
        let (target, pull) = targeted.await?;
        if let Some(queue) = self.merge_queue(daemon, &target).await? {
            let changed = self.change_queue(daemon, &target, &pull, &action, &queue, caller);
            return changed.await;
        }
        let mut action = action;
        configure_merge(daemon, target.own_place(), &mut action).await?;
        let acted = self.targeted_item_action(daemon, &target, ItemKind::Pr, &pull, action, caller);
        Ok(PullMerge {
            item: acted.await?,
            queue: None,
        })
    }

    /// The merge queue's settings in the registered repository of `target`,
    /// or `None` where its queue is off or no registered repository is its.
    pub(crate) async fn merge_queue(
        &self,
        daemon: &dyn Daemon,
        target: &ForgeTarget,
    ) -> Result<Option<QueueSettings>> {
        let Some(repository) = target_repository(daemon, &self.forges, target).await? else {
            return Ok(None);
        };
        let checkout = daemon.repositories().repository(&repository).await?.path;
        committed_settings(&checkout).await
    }
}
