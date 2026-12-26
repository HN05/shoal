pub mod action;
pub mod assignment;
pub mod attach;
pub mod comment;
pub mod commits;
pub mod create;
pub mod dependency;
pub(crate) mod discussion;
pub mod issue;
pub mod item;
pub mod list;
pub mod merging;
mod milestone;
pub mod pull_diff;
pub mod reaction;
pub mod reference;
pub mod retarget;
pub mod revert;
pub mod review;
pub mod sub_issue;

use anyhow::{Context, Result};
use serde_json::Value;

use crate::{
    items::{comment::Found, create::Head, item::ItemRequests, reaction::Subject},
    transport::{
        account::Account,
        api::Request,
        backend::{Backend, LoginHint},
    },
};
use shoal_forge_types::items::action::same_user;
use shoal_forge_types::{
    ForgeRepo,
    activity::view::PrCommit,
    backends::ForgeKind,
    items::{
        action::Edit,
        create::{NewIssue, NewPull},
        item::{Current, Item, ItemState},
        link::ItemKind,
        list::Search,
    },
    numbers::{IssueNumber, PullNumber},
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait ItemShapes {
    fn pull_resource(&self) -> &'static str;

    fn number_field(&self) -> &'static str;

    fn pull_commit(&self, entry: &Value) -> Result<PrCommit>;

    fn current(
        &self,
        repo: &ForgeRepo,
        kind: ItemKind,
        number: u64,
        value: &Value,
    ) -> Result<Current> {
        self.listed_item(repo, kind, number, value)
    }

    fn listed_item(
        &self,
        repo: &ForgeRepo,
        kind: ItemKind,
        number: u64,
        value: &Value,
    ) -> Result<Current>;

    fn numbers_items_together(&self) -> bool;

    fn pull_head_ref(&self, number: PullNumber) -> Option<String>;

    fn comment(&self, repo: &ForgeRepo, item: &Item, body: &str) -> Request;

    fn set_state(&self, repo: &ForgeRepo, item: &Item, state: ItemState) -> Result<Request>;

    fn has_head(&self, repo: &ForgeRepo, pull: &Value, head: &Head<'_>) -> bool;

    fn edit_comment(
        &self,
        repo: &ForgeRepo,
        kind: ItemKind,
        number: u64,
        subject: Subject,
        body: &str,
    ) -> Result<Request>;
}

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Items: ItemShapes + Backend {
    fn pull_commits_newest_first(&self) -> bool {
        true
    }

    fn pull_commit_limit(&self) -> Option<usize> {
        None
    }

    fn pull_commits_path(&self) -> &'static str {
        "commits"
    }

    /// The forge returns at least the first `search.limit` matches; the caller
    /// drops those beyond it and those in a state the search leaves out.
    async fn list_items(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        kind: ItemKind,
        search: &Search,
    ) -> Result<Vec<Item>>;

    /// The numbers of the items [`Items::list_items`] finds, which a forge
    /// that reads each listed item in full lists without those reads.
    async fn list_numbers(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        kind: ItemKind,
        search: &Search,
    ) -> Result<Vec<u64>> {
        let items = self.list_items(repo, account, kind, search).await?;
        Ok((items.into_iter())
            .filter(|item| search.includes(item.state))
            .map(|item| item.number)
            .collect())
    }

    async fn issue_state(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<ItemState> {
        Ok(self.issue_details(repo, account, number).await?.item.state)
    }

    async fn issue_details(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Current> {
        repo.read(account, ItemKind::Issue, number.get())
            .await
            .hint_login(self)
    }

    async fn pull_details(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<Current> {
        repo.read(account, ItemKind::Pr, number.get())
            .await
            .hint_login(self)
    }

    async fn prepare_edit(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _edit: &Edit,
        _current: &mut Current,
    ) -> Result<()> {
        Ok(())
    }

    fn edit(&self, repo: &ForgeRepo, current: &Current, edit: &Edit) -> Result<Vec<Request>>;

    fn reply_key(&self) -> (&'static str, &'static str);

    async fn open_pulls_from(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        head: &Head<'_>,
    ) -> Result<Vec<Value>>;

    fn branch_read(&self, repo: &ForgeRepo, branch: &str) -> (Request, &'static str);

    fn new_pull(&self, repo: &ForgeRepo, pull: &NewPull) -> Request;

    fn new_issue(&self, repo: &ForgeRepo, issue: &NewIssue) -> Request;

    fn labels_issue_after_opening(&self) -> bool {
        false
    }

    async fn own_assignee(&self, repo: &ForgeRepo, account: &Account) -> Result<Option<String>> {
        self.own_login(repo, account).await
    }

    async fn wrote(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        _kind: ItemKind,
        _number: u64,
        comment: &Found,
    ) -> Result<bool> {
        let login = (self.own_login(repo, account).await?)
            .context("editing a comment needs a login on the forge")?;
        Ok(same_user(&comment.author, &login))
    }
}
