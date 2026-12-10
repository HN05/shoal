use anyhow::{Context, Result};

use crate::{
    RepoRequests,
    capability::CapabilityRequests,
    items::{Items, action::ActionRequests},
    transport::account::Account,
    updates::Edited,
};
use shoal_forge_types::items::action::same_user;
use shoal_forge_types::{
    ForgeRepo,
    capability::Capability,
    items::{
        action::{Action, Edit},
        item::{Item, ItemState},
        link::ItemKind,
        reference::ItemRef,
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignment {
    pub login: String,
    pub added: bool,
    pub others: Vec<String>,
    pub edited: Edited,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unassignment {
    pub removed: bool,
    pub others: Vec<String>,
    pub edited: Edited,
}

#[shoal_forge_derive::extension(pub AssignmentRequests)]
impl ForgeRepo {
    pub async fn assign_own(
        &self,
        account: &Account,
        issue: &ItemRef,
    ) -> Result<Option<Assignment>> {
        issue.belongs_to(self)?;
        let number = issue.issue()?;
        let Some(login) = self.assigning_login(account).await? else {
            return Ok(None);
        };
        let current = self.issue_details(account, number).await?.item;
        let assigned = has_assignee(&current, &login);
        let added = !assigned && current.state == ItemState::Open;
        let edited = match added {
            true => {
                let edit = Edit {
                    add_assignees: vec![login.clone()],
                    ..Edit::default()
                };
                edit_assignees(self, account, issue, edit).await?
            }
            false => Edited::default(),
        };
        let others = besides(current.assignees, &login);
        Ok(Some(Assignment {
            login,
            added,
            others,
            edited,
        }))
    }

    pub async fn assignee_login(&self, account: &Account) -> Result<Option<String>> {
        if !account.has_login(self) {
            return Ok(None);
        }
        self.kind().own_assignee(self, account).await
    }

    pub async fn unassign_own(
        &self,
        account: &Account,
        issue: &ItemRef,
    ) -> Result<Option<Unassignment>> {
        issue.belongs_to(self)?;
        let Some(login) = self.assigning_login(account).await? else {
            return Ok(None);
        };
        take_off(self, account, issue, &login).await.map(Some)
    }

    pub async fn others_assigned(
        &self,
        account: &Account,
        issue: &ItemRef,
    ) -> Result<Option<Vec<String>>> {
        issue.belongs_to(self)?;
        let Some(login) = self.assigning_login(account).await? else {
            return Ok(None);
        };
        let current = self.issue_details(account, issue.issue()?).await?.item;
        Ok(Some(besides(current.assignees, &login)))
    }

    async fn assigning_login(&self, account: &Account) -> Result<Option<String>> {
        if !account.has_login(self) {
            return Ok(None);
        }
        self.require(Capability::IssueAssignees)?;
        let login = (self.kind().own_assignee(self, account).await?)
            .context("the forge did not report the account's login")?;
        Ok(Some(login))
    }

    pub async fn unassign(
        &self,
        account: &Account,
        issue: &ItemRef,
        login: &str,
    ) -> Result<Unassignment> {
        issue.belongs_to(self)?;
        take_off(self, account, issue, login).await
    }
}

async fn take_off(
    repo: &ForgeRepo,
    account: &Account,
    issue: &ItemRef,
    login: &str,
) -> Result<Unassignment> {
    let number = issue.issue()?;
    let current = repo.issue_details(account, number).await?.item;
    let removed = current.state == ItemState::Open && has_assignee(&current, login);
    let edited = match removed {
        true => {
            let edit = Edit {
                remove_assignees: vec![login.to_owned()],
                ..Edit::default()
            };
            edit_assignees(repo, account, issue, edit).await?
        }
        false => Edited::default(),
    };
    let others = besides(current.assignees, login);
    Ok(Unassignment {
        removed,
        others,
        edited,
    })
}

async fn edit_assignees(
    repo: &ForgeRepo,
    account: &Account,
    issue: &ItemRef,
    edit: Edit,
) -> Result<Edited> {
    let number = issue.issue()?.get();
    let acted = (repo.apply(account, ItemKind::Issue, number, &Action::edit(edit))).await?;
    Ok(acted.edited)
}

fn besides(assignees: Vec<String>, login: &str) -> Vec<String> {
    (assignees.into_iter())
        .filter(|assignee| !same_user(assignee, login))
        .collect()
}

fn has_assignee(item: &Item, login: &str) -> bool {
    (item.assignees.iter()).any(|assignee| same_user(assignee, login))
}

#[cfg(test)]
mod tests;
