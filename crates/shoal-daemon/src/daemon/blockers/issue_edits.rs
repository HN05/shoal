//! Changes of an issue's own blockers, which `shoal issue edit` and
//! `shoal issue open` ask for: the links service names the issue and its
//! items, and the spaces service records them.
use anyhow::Result;
use shoal_forge_types::items::{
    dependency::{BlockerChanges, IssueBlockers},
    reference::ItemInput,
};
use shoal_protocol::links::OpenOutcome;
use shoal_protocol::protocol::RepoTarget;

use crate::daemon::{Manager, scope::Caller};

impl Manager {
    /// Add and remove the blockers `changes` names of the issue `item`
    /// names in `target`, or of the space's linked issue, and tell the
    /// agents of the spaces whose blockers a removal lifted, also when a
    /// later change fails.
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
        for cleared in &changed.cleared {
            self.tell_cleared(cleared).await;
        }
        if !changed.cleared.is_empty() {
            // A restore that waited for a space to stop being blocked may
            // be due now.
            self.agents.agent_queue().wake();
        }
        if let Some(failure) = changed.failure {
            return Err(failure);
        }
        Ok(IssueBlockers {
            issue,
            blockers: changed.blockers,
        })
    }

    /// `outcome` of opening an issue in `target`, once `blockers` are
    /// recorded on the issue it opened. A failure is a warning, since the
    /// issue stands, and a proposal records none, since no issue is open.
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
        let mut opened = match outcome {
            OpenOutcome::Opened(opened) => opened,
            OpenOutcome::Proposed(mut proposed) => {
                proposed.warnings.push(
                    "the blockers wait for the issue: record them with `shoal issue edit \
                     --add-blocker` once it opens"
                        .to_owned(),
                );
                return OpenOutcome::Proposed(proposed);
            }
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
