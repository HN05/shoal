//! Issues and PRs: reading, opening and changing them.
pub mod action;
pub mod assignment;
pub mod attach;
pub mod comment;
pub mod create;
pub(crate) mod discussion;
pub mod issue;
pub mod item;
pub mod list;
pub(crate) mod merging;
mod milestone;
pub mod reaction;
pub mod reference;
pub mod retarget;
pub mod revert;
pub mod review;

use anyhow::{Context, Result};
use serde_json::Value;

use crate::{
    conventions::Lookup,
    items::{comment::Found, create::Head, item::ItemRequests, reaction::Subject},
    transport::{
        account::Account,
        api::Request,
        backend::{Backend, LoginHint},
    },
};
use shoal_forge_types::{
    ForgeRepo,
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

/// How the forge shapes issues and PRs: where its API keeps them, the
/// fields that name them, the requests that comment on them and change their
/// state, and where it looks for a new one's description templates.
#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait ItemShapes {
    /// The REST collection PRs are under.
    fn pull_resource(&self) -> &'static str;

    /// The field that holds an issue's or PR's number in the repository.
    fn number_field(&self) -> &'static str;

    /// The field that holds a commit's full ID in a list of PR commits.
    fn commit_field(&self) -> &'static str;

    /// The item an item endpoint returned as `value`; an issue read that
    /// returns a PR is refused.
    fn current(
        &self,
        repo: &ForgeRepo,
        kind: ItemKind,
        number: u64,
        value: &Value,
    ) -> Result<Current>;

    /// Whether issues and PRs share one sequence, so a number names one item.
    fn numbers_items_together(&self) -> bool;

    /// The ref a remote of the repository keeps PR `number`'s head
    /// commit under, where the forge keeps one after its branch goes.
    fn pull_head_ref(&self, number: PullNumber) -> Option<String>;

    fn comment(&self, repo: &ForgeRepo, item: &Item, body: &str) -> Request;

    fn set_state(&self, repo: &ForgeRepo, item: &Item, state: ItemState) -> Result<Request>;

    /// Whether a listed PR's head is `head`.
    fn has_head(&self, repo: &ForgeRepo, pull: &Value, head: &Head<'_>) -> bool;

    /// The request that replaces the body of the comment `subject` of item
    /// `number`.
    fn edit_comment(
        &self,
        repo: &ForgeRepo,
        kind: ItemKind,
        number: u64,
        subject: Subject,
        body: &str,
    ) -> Result<Request>;

    /// Where the forge looks for the description templates of a new item
    /// of `kind`, in its lookup order.
    fn template_lookups(&self, kind: ItemKind) -> Vec<(&'static str, Lookup)>;
}

/// What each forge does its own way with issues and PRs.
#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Items: ItemShapes + Backend {
    /// Issues or PRs that `search` matches, newest first, through the
    /// forge's search where it has one: the first `search.limit` matches at
    /// least. The caller drops items beyond the limit and those in a state
    /// the search leaves out.
    async fn list_items(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        kind: ItemKind,
        search: &Search,
    ) -> Result<Vec<Item>>;

    /// An issue's state; a PR's number is refused.
    async fn issue_state(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<ItemState> {
        Ok(self.issue_details(repo, account, number).await?.item.state)
    }

    /// An issue, open or closed.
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

    /// The URLs of the open issues the forge records as blocking an issue.
    /// A forge that records no blocking issues lists none.
    async fn open_issue_blockers(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _number: IssueNumber,
    ) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    /// The PR `number`, for checking out its head.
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

    /// Read what `edit` needs beyond `current` before it is planned.
    async fn prepare_edit(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _edit: &Edit,
        _current: &mut Current,
    ) -> Result<()> {
        Ok(())
    }

    /// The requests that change `current` as `edit` says, in order.
    fn edit(&self, repo: &ForgeRepo, current: &Current, edit: &Edit) -> Result<Vec<Request>>;

    /// Where activity records a reply in a review thread.
    fn reply_key(&self) -> (&'static str, &'static str);

    /// The open PRs that may have `head` as their head, filtered as far
    /// as the forge can.
    async fn open_pulls_from(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        head: &Head<'_>,
    ) -> Result<Vec<Value>>;

    /// The request that reads `branch`, and the JSON pointer to its commit
    /// in the response.
    fn branch_read(&self, repo: &ForgeRepo, branch: &str) -> (Request, &'static str);

    fn new_pull(&self, repo: &ForgeRepo, pull: &NewPull) -> Request;

    fn new_issue(&self, repo: &ForgeRepo, issue: &NewIssue) -> Request;

    /// Whether a new issue's labels are added after opening it, because
    /// opening it cannot set them by name.
    fn labels_issue_after_opening(&self) -> bool {
        false
    }

    /// How `account` is named among an item's assignees, as edits name it:
    /// its login; none when it reads anonymously.
    async fn own_assignee(&self, repo: &ForgeRepo, account: &Account) -> Result<Option<String>> {
        self.own_login(repo, account).await
    }

    /// Whether the login of `account` wrote `comment` of item `number`.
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
        Ok(comment.author.eq_ignore_ascii_case(&login))
    }
}
