use anyhow::{Context, Result};
use serde_json::Value;
use shoal_refs::{BranchName, CommitId};

use crate::{
    capability::CapabilityRequests,
    items::{
        ItemShapes, Items,
        action::ActionSteps,
        attach::{AttachRequests, AttachSteps, Pending},
        item::ItemRequests,
    },
    transport::{
        account::Account,
        api::{Request, TransportRequests},
    },
};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        action::{Action, Edit, MilestoneChange},
        create::{NewIssue, NewPull},
        item::{Item, ItemState, PrSummary},
        link::ItemKind,
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    pub item: Item,
    pub unfinished: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Head<'a> {
    pub repository: &'a str,
    pub branch: &'a BranchName,
}

impl Head<'_> {
    pub(crate) fn owner(&self) -> &str {
        self.repository.split('/').next().unwrap_or_default()
    }
}

#[shoal_forge_derive::extension(pub CreateRequests, pub(crate) CreateSteps)]
impl ForgeRepo {
    pub async fn branch_commit(&self, account: &Account, branch: &BranchName) -> Result<CommitId> {
        let (request, pointer) = self.kind().branch_read(self, branch.as_str());
        let read = self
            .send(account, &request)
            .await
            .with_context(|| format!("could not read branch {branch} of {}", self.path))?;
        read.pointer(pointer)
            .and_then(Value::as_str)
            .map(CommitId::from)
            .with_context(|| format!("the forge did not report the commit of branch {branch}"))
    }

    pub async fn open_pull_for(
        &self,
        account: &Account,
        branch: &BranchName,
        head_repository: Option<&str>,
    ) -> Result<Option<u64>> {
        let head = Head {
            repository: head_repository.unwrap_or(&self.path),
            branch,
        };
        let pulls = self.kind().open_pulls_from(self, account, &head).await?;
        pulls
            .iter()
            .find(|pull| self.kind().has_head(self, pull, &head))
            .map(|pull| self.created_number(pull))
            .transpose()
    }

    pub async fn create_pull(&self, account: &Account, pull: &NewPull) -> Result<Created> {
        let (posted, follow_up) = self.post_pull(account, pull).await?;
        Ok(self.finish_posted(account, posted, &follow_up).await)
    }

    pub async fn post_pull(&self, account: &Account, pull: &NewPull) -> Result<(Item, Edit)> {
        self.require_all(pull.needs())?;
        let per_item = self.check_uploads(account, &pull.attachments).await?;
        let (body, pending) = self
            .new_body(account, &pull.body, &pull.attachments, per_item)
            .await?;
        let pull = NewPull {
            body,
            ..pull.clone()
        };
        let created = self
            .send(account, &self.create_pull_request(&pull))
            .await
            .context("could not open the PR")?;
        let summary = PrSummary {
            head: pull.head,
            base: pull.base,
            draft: pull.draft,
            head_commit: None,
        };
        let posted = Item {
            pr: Some(summary),
            ..self.posted_item(ItemKind::Pr, &created, pull.title, Vec::new())?
        };
        let follow_up = Edit {
            add_labels: pull.labels,
            add_reviewers: pull.reviewers,
            add_assignees: pull.assignees,
            milestone: pull.milestone.map(MilestoneChange::Set),
            ..pending_edit(pending)
        };
        Ok((posted, follow_up))
    }

    fn create_pull_request(&self, pull: &NewPull) -> Request {
        self.kind().new_pull(self, pull)
    }

    pub async fn create_issue(&self, account: &Account, issue: &NewIssue) -> Result<Created> {
        let (posted, follow_up) = self.post_issue(account, issue).await?;
        Ok(self.finish_posted(account, posted, &follow_up).await)
    }

    /// The posted item exists, so a failed finish returns it for the caller to
    /// record instead of failing, and a retry cannot open another.
    pub(crate) async fn finish_posted(
        &self,
        account: &Account,
        posted: Item,
        follow_up: &Edit,
    ) -> Created {
        match (self.finish_item(account, posted.kind, posted.number, follow_up)).await {
            Ok(item) => Created {
                item,
                unfinished: None,
            },
            Err(error) => Created {
                item: self.after_failed_finish(account, posted, follow_up).await,
                unfinished: Some(format!("{error:#}")),
            },
        }
    }

    async fn after_failed_finish(&self, account: &Account, posted: Item, follow_up: &Edit) -> Item {
        if *follow_up == Edit::default() {
            return posted;
        }
        match self.read(account, posted.kind, posted.number).await {
            Ok(read) => read.item,
            Err(_) => posted,
        }
    }

    /// Forgejo takes labels only by ID on creation, so the finishing edit adds
    /// them.
    pub async fn post_issue(&self, account: &Account, issue: &NewIssue) -> Result<(Item, Edit)> {
        self.require_all(issue.needs())?;
        let per_item = self.check_uploads(account, &issue.attachments).await?;
        let (body, pending) = self
            .new_body(account, &issue.body, &issue.attachments, per_item)
            .await?;
        let issue = NewIssue {
            body,
            ..issue.clone()
        };
        let created = self
            .send(account, &self.issue_request(&issue))
            .await
            .context("could not open the issue")?;
        let (posted_labels, add_labels) = if self.kind().labels_issue_after_opening() {
            (Vec::new(), issue.labels)
        } else {
            (issue.labels, Vec::new())
        };
        let posted = self.posted_item(ItemKind::Issue, &created, issue.title, posted_labels)?;
        let follow_up = Edit {
            add_labels,
            add_assignees: issue.assignees,
            milestone: issue.milestone.map(MilestoneChange::Set),
            ..pending_edit(pending)
        };
        Ok((posted, follow_up))
    }

    fn posted_item(
        &self,
        kind: ItemKind,
        created: &Value,
        title: String,
        labels: Vec<String>,
    ) -> Result<Item> {
        let number = self.created_number(created)?;
        Ok(Item {
            kind,
            number,
            url: self.item_url(kind, number)?,
            title,
            state: ItemState::Open,
            labels,
            assignees: Vec::new(),
            milestone: None,
            pr: None,
        })
    }

    pub async fn finish_item(
        &self,
        account: &Account,
        kind: ItemKind,
        number: u64,
        follow_up: &Edit,
    ) -> Result<Item> {
        let opened = format!("{} was opened", kind.selector(number));
        if *follow_up == Edit::default() {
            let read = self.read(account, kind, number).await;
            return read
                .map(|read| read.item)
                .with_context(|| format!("{opened}, but reading it failed"));
        }
        self.act(account, kind, number, &Action::edit(follow_up.clone()))
            .await
            .with_context(|| match kind {
                ItemKind::Issue => format!(
                    "{opened}, but labeling it, assigning it, setting its milestone or attaching its files failed"
                ),
                ItemKind::Pr => format!(
                    "{opened}, but labeling it, requesting reviews, assigning it, setting its milestone or attaching its files failed"
                ),
            })
    }

    fn issue_request(&self, issue: &NewIssue) -> Request {
        self.kind().new_issue(self, issue)
    }

    fn created_number(&self, created: &Value) -> Result<u64> {
        created[self.kind().number_field()]
            .as_u64()
            .context("the forge did not report the new item's number")
    }
}

pub(crate) fn pending_edit(pending: Option<Pending>) -> Edit {
    match pending {
        Some(pending) => Edit {
            body: Some(pending.body),
            attachments: pending.attachments,
            ..Edit::default()
        },
        None => Edit::default(),
    }
}

#[cfg(test)]
mod tests;
