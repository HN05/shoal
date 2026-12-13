//! Changes of an issue's own blockers, which `shoal issue edit` and
//! `shoal issue open` ask for: the links service names the issue and its
//! items, and the spaces service records them.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::blockers::{ChangedBlockers, IssueBlockerEdit};
use shoal_forge_types::items::{
    dependency::{BlockerChanges, IssueBlockers},
    reference::ItemInput,
};
use shoal_protocol::links::OpenOutcome;
use shoal_protocol::protocol::RepoTarget;

use crate::daemon::{Manager, scope::Caller};

impl shoal_links::daemon::IssueBlockers for Manager {
    fn change_issue_blockers(
        &self,
        edit: IssueBlockerEdit,
    ) -> BoxFuture<'_, Result<ChangedBlockers>> {
        Box::pin(self.spaces.change_issue_blockers(self, edit))
    }
}

impl Manager {
    /// Add and remove the blockers `changes` names of the issue `item`
    /// names in `target`, or of the space's linked issue.
    pub(crate) async fn edit_issue_blockers(
        &self,
        target: &RepoTarget,
        item: Option<ItemInput>,
        changes: &BlockerChanges,
        caller: &Caller,
    ) -> Result<IssueBlockers> {
        let edit = (self
            .links
            .issue_blocker_edit(self, target, item, changes, caller))
        .await?;
        let issue = edit.issue.clone();
        let changed = self.spaces.change_issue_blockers(self, edit).await?;
        if let Some(failure) = changed.failure {
            return Err(failure);
        }
        Ok(IssueBlockers {
            issue,
            blockers: changed.blockers,
        })
    }

    pub(crate) async fn record_new_issue_blockers(
        &self,
        target: &RepoTarget,
        outcome: OpenOutcome,
        blockers: Vec<ItemInput>,
        caller: &Caller,
    ) -> OpenOutcome {
        if blockers.is_empty() {
            return outcome;
        }
        let OpenOutcome::Opened(mut opened) = outcome else {
            return outcome;
        };
        let changes = BlockerChanges {
            add: blockers,
            remove: Vec::new(),
        };
        // The new issue's URL names its repository.
        let target = RepoTarget {
            context: target.context.clone(),
            repository: None,
        };
        let item = Some(ItemInput::Url(opened.item.url.clone()));
        match (self.edit_issue_blockers(&target, item, &changes, caller)).await {
            Ok(recorded) => opened.blockers = recorded.blockers,
            Err(error) => (opened.warnings).push(format!("blockers not recorded: {error:#}")),
        }
        OpenOutcome::Opened(opened)
    }
}
