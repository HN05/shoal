use anyhow::{Result, ensure};

use crate::{RepoRequests, items::Items, transport::account::Account};
use shoal_forge_types::{
    ForgeRepo,
    items::{issue::IssueDetails, item::ItemState, reference::ItemRef},
    numbers::IssueNumber,
};

#[shoal_forge_derive::extension(pub IssueRequests, pub(crate) IssueSteps)]
impl ForgeRepo {
    pub async fn read_issue(
        &self,
        account: &Account,
        issue: &ItemRef,
        closed: bool,
    ) -> Result<IssueDetails> {
        issue.belongs_to(self)?;
        let number = issue.issue()?;
        let details = match closed {
            true => self.issue_details(account, number).await?,
            false => self.open_issue_details(account, number).await?,
        };
        Ok(IssueDetails {
            number,
            url: issue.clone(),
            title: details.item.title,
            details: details.body,
            labels: details.item.labels,
            comments: details.comments,
        })
    }

    pub async fn open_issue_details(
        &self,
        account: &Account,
        number: IssueNumber,
    ) -> Result<shoal_forge_types::items::item::Current> {
        let issue = self.issue_details(account, number).await?;
        require_open(issue.item.state)?;
        Ok(issue)
    }

    pub async fn state_of_issue(&self, account: &Account, issue: &ItemRef) -> Result<ItemState> {
        issue.belongs_to(self)?;
        self.issue_state(account, issue.issue()?).await
    }

    pub(crate) async fn issue_state(
        &self,
        account: &Account,
        number: IssueNumber,
    ) -> Result<ItemState> {
        self.kind().issue_state(self, account, number).await
    }
}

fn require_open(state: ItemState) -> Result<()> {
    ensure!(state == ItemState::Open, ClosedIssue);
    Ok(())
}

/// No fallback that takes an unread issue by its URL may swallow this
/// refusal.
#[derive(Debug)]
pub struct ClosedIssue;

impl std::fmt::Display for ClosedIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("issue is already closed; reopen it before starting an issue workspace")
    }
}

impl std::error::Error for ClosedIssue {}
