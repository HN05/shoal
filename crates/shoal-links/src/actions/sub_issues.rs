use anyhow::{Result, bail};
use shoal_daemon_base::callers::Caller;
use shoal_forge::items::sub_issue::{SubIssueEdit, SubIssueRequests};
use shoal_forge_types::items::{
    action::{Action, Edit},
    link::{ItemKind, LinkKind},
    reference::{ItemInput, ItemRef},
    sub_issue::{SubIssueChanges, SubIssueList},
};
use shoal_protocol::protocol::RepoTarget;

use super::issue_blockers::named_items;
use crate::{Links, daemon::Daemon, place::Access, target::ForgeTarget};

impl Links {
    /// Add and remove the sub-issues `changes` names of the issue `input`
    /// names in the `target` repository, or of the space's linked issue,
    /// and list its sub-issues after.
    pub async fn edit_sub_issues(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: Option<ItemInput>,
        changes: &SubIssueChanges,
        caller: &Caller,
    ) -> Result<SubIssueList> {
        let targeted = self.target_item(
            daemon,
            target,
            input,
            ItemKind::Issue,
            Access::Change,
            caller,
        );
        let (target, issue) = targeted.await?;
        let account = self.target_account(&target, Access::Change, caller);
        let forge = target.forge()?;
        let number = issue.issue()?;
        let add = issues(named_items(forge, &account, &changes.add).await?)?;
        let remove = issues(named_items(forge, &account, &changes.remove).await?)?;
        for child in &add {
            let edit = forge.add_sub_issue(&account, number, child);
            (self.edit_sub_issues_of(daemon, &target, &issue, edit, caller)).await?;
        }
        for child in &remove {
            let edit = forge.remove_sub_issue(&account, number, child);
            (self.edit_sub_issues_of(daemon, &target, &issue, edit, caller)).await?;
        }
        let sub_issues = forge.sub_issues(&account, number).await?;
        Ok(SubIssueList { issue, sub_issues })
    }

    /// Make `edit` of the sub-issues of `issue`, and write the body it
    /// leaves as any edit of the issue is written. The claims of that edit
    /// are held from before `edit` reads the body, so no other rewrite of
    /// the body, such as its "Blocked by" section, lands in between.
    async fn edit_sub_issues_of(
        &self,
        daemon: &dyn Daemon,
        target: &ForgeTarget,
        issue: &ItemRef,
        edit: impl Future<Output = Result<SubIssueEdit>>,
        caller: &Caller,
    ) -> Result<()> {
        let _claims = self.claim_item_action(target, issue, true).await?;
        let SubIssueEdit::Body(body) = edit.await? else {
            return Ok(());
        };
        let action = Action::edit(Edit {
            body: Some(body),
            ..Edit::default()
        });
        let acted = self.apply_item_action(daemon, target, ItemKind::Issue, issue, action, caller);
        acted.await.map(drop)
    }
}

/// `items`, each an issue, as only an issue is a sub-issue.
fn issues(items: Vec<ItemRef>) -> Result<Vec<ItemRef>> {
    if let Some(other) = items.iter().find(|item| item.kind() != LinkKind::Issue) {
        bail!("{other} is no issue, and only an issue is a sub-issue");
    }
    Ok(items)
}

#[cfg(test)]
mod tests;
