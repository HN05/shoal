//! The forge items spaces read, for the tests that reach them.
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_forge_types::activity::status::PrStatus;
use shoal_forge_types::ci::run_action::Run;
use shoal_forge_types::items::issue::IssueDetails;
use shoal_forge_types::items::item::Item;
use shoal_forge_types::items::link::{ItemKind, Selection};
use shoal_forge_types::items::list::Search;
use shoal_forge_types::items::reference::{ItemInput, ItemRef};
use shoal_forge_types::{ForgeRepo, PullRequest};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::links::{issue, pr};
use shoal_protocol::model::{Selected, Space};
use shoal_protocol::progress::Blocker;
use shoal_protocol::protocol::{ItemContext, RepoTarget};
use shoal_protocol::status::IssueStatus;

use crate::daemon::{Items, OpenIssue};
use crate::repository::Selector;
use crate::scope::Caller;
use crate::stand_in::Recorded;

/// Where the fixture's spaces read their forge: their worktree, or their
/// repository's checkout.
impl Items for Recorded {
    fn acting_repository<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<RepositoryId>> {
        let repository = space.repository_id().cloned();
        Box::pin(async { repository.context("a chat without a repository acts in none here") })
    }

    fn origin_path<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<PathBuf>> {
        Box::pin(async move {
            match (space.worktree(), space.repository_id()) {
                (Some(worktree), _) => Ok(worktree.path.clone()),
                (None, Some(id)) => Ok(self.find_repository(Selector::from(id)).await?.path),
                (None, None) => bail!("a chat without a repository reads no forge here"),
            }
        })
    }

    fn read_pull_title<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<String>> {
        Items::read_pull_title(&Absent, checkout, input)
    }

    fn space_forge<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<ForgeRepo>> {
        Items::space_forge(&Absent, space)
    }

    fn linked_states<'a>(
        &'a self,
        remote: &'a Result<Option<String>>,
        pr_cleanup: Option<&'a pr::Registration>,
        issues: &'a [issue::Registration],
    ) -> BoxFuture<'a, (Vec<PrStatus>, Vec<IssueStatus>)> {
        Items::linked_states(&Absent, remote, pr_cleanup, issues)
    }

    fn explicit_item<'a>(
        &'a self,
        checkout: &'a Path,
        selection: &'a Selection,
    ) -> BoxFuture<'a, Result<Option<ItemRef>>> {
        Items::explicit_item(&Absent, checkout, selection)
    }

    fn issue_blockers<'a>(
        &'a self,
        context: &'a ItemContext,
        item: &'a ItemInput,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Blocker>>> {
        Items::issue_blockers(&Absent, context, item, caller)
    }

    fn issue_details<'a>(
        &'a self,
        context: &'a ItemContext,
        item: &'a ItemInput,
        closed: bool,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<IssueDetails>> {
        Items::issue_details(&Absent, context, item, closed, caller)
    }

    fn issue_forge<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<(ForgeRepo, ItemRef)>> {
        Items::issue_forge(&Absent, checkout, input)
    }

    fn pull_request<'a>(
        &'a self,
        context: &'a ItemContext,
        item: &'a ItemInput,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<PullRequest>> {
        Items::pull_request(&Absent, context, item, caller)
    }

    fn launch_run<'a>(
        &'a self,
        context: &'a ItemContext,
        run: &'a ItemInput,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Run>> {
        Items::launch_run(&Absent, context, run, caller)
    }

    fn list_items<'a>(
        &'a self,
        context: &'a ItemContext,
        kind: ItemKind,
        search: &'a Search,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Item>>> {
        Items::list_items(&Absent, context, kind, search, caller)
    }

    fn list_runs<'a>(
        &'a self,
        context: &'a ItemContext,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Run>>> {
        Items::list_runs(&Absent, context, caller)
    }

    /// An issue named by its URL reads as open, as the forge answers.
    fn read_open_issue<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<OpenIssue>> {
        let ItemInput::Url(url) = input else {
            return Items::read_open_issue(&Absent, checkout, input);
        };
        let issue = OpenIssue {
            url: url.clone(),
            title: format!("Issue {url}"),
            labels: Vec::new(),
        };
        Box::pin(async { Ok(issue) })
    }

    fn select_context_items<'a>(
        &'a self,
        target: &'a RepoTarget,
        selection: &'a Selection,
        elsewhere: bool,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Selected>> {
        Items::select_context_items(&Absent, target, selection, elsewhere, caller)
    }

    fn selected_items<'a>(
        &'a self,
        space: &'a Space,
        selection: &'a Selection,
    ) -> BoxFuture<'a, Result<Vec<ItemRef>>> {
        Items::selected_items(&Absent, space, selection)
    }
}

/// Where the fixture's spaces read their forge, which no read reaches: a
/// selection names no item of its own, a linked item has no state, and an
/// issue cannot be read.
pub(crate) struct Offline(pub(crate) Recorded);

impl Items for Offline {
    fn acting_repository<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<RepositoryId>> {
        Items::acting_repository(&self.0, space)
    }

    fn origin_path<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<PathBuf>> {
        Items::origin_path(&self.0, space)
    }

    fn read_pull_title<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<String>> {
        Items::read_pull_title(&Absent, checkout, input)
    }

    fn space_forge<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<ForgeRepo>> {
        Items::space_forge(&Absent, space)
    }

    fn linked_states<'a>(
        &'a self,
        _: &'a Result<Option<String>>,
        _: Option<&'a pr::Registration>,
        _: &'a [issue::Registration],
    ) -> BoxFuture<'a, (Vec<PrStatus>, Vec<IssueStatus>)> {
        Box::pin(async { Default::default() })
    }

    fn explicit_item<'a>(
        &'a self,
        _: &'a Path,
        _: &'a Selection,
    ) -> BoxFuture<'a, Result<Option<ItemRef>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn issue_blockers<'a>(
        &'a self,
        context: &'a ItemContext,
        item: &'a ItemInput,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Blocker>>> {
        Items::issue_blockers(&Absent, context, item, caller)
    }

    fn issue_details<'a>(
        &'a self,
        _: &'a ItemContext,
        _: &'a ItemInput,
        _: bool,
        _: &'a Caller,
    ) -> BoxFuture<'a, Result<IssueDetails>> {
        Box::pin(async { bail!("the issue cannot be read") })
    }

    fn issue_forge<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<(ForgeRepo, ItemRef)>> {
        Items::issue_forge(&Absent, checkout, input)
    }

    fn pull_request<'a>(
        &'a self,
        context: &'a ItemContext,
        item: &'a ItemInput,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<PullRequest>> {
        Items::pull_request(&Absent, context, item, caller)
    }

    fn launch_run<'a>(
        &'a self,
        context: &'a ItemContext,
        run: &'a ItemInput,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Run>> {
        Items::launch_run(&Absent, context, run, caller)
    }

    fn list_items<'a>(
        &'a self,
        context: &'a ItemContext,
        kind: ItemKind,
        search: &'a Search,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Item>>> {
        Items::list_items(&Absent, context, kind, search, caller)
    }

    fn list_runs<'a>(
        &'a self,
        context: &'a ItemContext,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Run>>> {
        Items::list_runs(&Absent, context, caller)
    }

    fn read_open_issue<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<OpenIssue>> {
        Items::read_open_issue(&Absent, checkout, input)
    }

    fn select_context_items<'a>(
        &'a self,
        target: &'a RepoTarget,
        selection: &'a Selection,
        elsewhere: bool,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Selected>> {
        Items::select_context_items(&Absent, target, selection, elsewhere, caller)
    }

    fn selected_items<'a>(
        &'a self,
        space: &'a Space,
        selection: &'a Selection,
    ) -> BoxFuture<'a, Result<Vec<ItemRef>>> {
        Items::selected_items(&Absent, space, selection)
    }
}

/// Where the fixture's spaces read their forge, which answers every PR read
/// with the one PR it holds, as its test last set it.
pub(crate) struct OnePull(
    pub(crate) Recorded,
    pub(crate) std::sync::Arc<std::sync::Mutex<PullRequest>>,
);

impl Items for OnePull {
    fn acting_repository<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<RepositoryId>> {
        Items::acting_repository(&self.0, space)
    }

    fn origin_path<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<PathBuf>> {
        Items::origin_path(&self.0, space)
    }

    fn read_pull_title<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<String>> {
        Items::read_pull_title(&self.0, checkout, input)
    }

    fn space_forge<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<ForgeRepo>> {
        Items::space_forge(&self.0, space)
    }

    fn linked_states<'a>(
        &'a self,
        remote: &'a Result<Option<String>>,
        pr_cleanup: Option<&'a pr::Registration>,
        issues: &'a [issue::Registration],
    ) -> BoxFuture<'a, (Vec<PrStatus>, Vec<IssueStatus>)> {
        Items::linked_states(&self.0, remote, pr_cleanup, issues)
    }

    fn explicit_item<'a>(
        &'a self,
        checkout: &'a Path,
        selection: &'a Selection,
    ) -> BoxFuture<'a, Result<Option<ItemRef>>> {
        Items::explicit_item(&self.0, checkout, selection)
    }

    fn issue_blockers<'a>(
        &'a self,
        context: &'a ItemContext,
        item: &'a ItemInput,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Blocker>>> {
        Items::issue_blockers(&self.0, context, item, caller)
    }

    fn issue_details<'a>(
        &'a self,
        context: &'a ItemContext,
        item: &'a ItemInput,
        closed: bool,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<IssueDetails>> {
        Items::issue_details(&self.0, context, item, closed, caller)
    }

    fn issue_forge<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<(ForgeRepo, ItemRef)>> {
        Items::issue_forge(&self.0, checkout, input)
    }

    fn pull_request<'a>(
        &'a self,
        _: &'a ItemContext,
        _: &'a ItemInput,
        _: &'a Caller,
    ) -> BoxFuture<'a, Result<PullRequest>> {
        let pull = match self.1.lock() {
            Ok(pull) => Ok(pull.clone()),
            Err(_) => Err(anyhow::anyhow!("the PR stand-in is poisoned")),
        };
        Box::pin(async { pull })
    }

    fn launch_run<'a>(
        &'a self,
        context: &'a ItemContext,
        run: &'a ItemInput,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Run>> {
        Items::launch_run(&self.0, context, run, caller)
    }

    fn list_items<'a>(
        &'a self,
        context: &'a ItemContext,
        kind: ItemKind,
        search: &'a Search,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Item>>> {
        Items::list_items(&self.0, context, kind, search, caller)
    }

    fn list_runs<'a>(
        &'a self,
        context: &'a ItemContext,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Run>>> {
        Items::list_runs(&self.0, context, caller)
    }

    fn read_open_issue<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<OpenIssue>> {
        Items::read_open_issue(&self.0, checkout, input)
    }

    fn select_context_items<'a>(
        &'a self,
        target: &'a RepoTarget,
        selection: &'a Selection,
        elsewhere: bool,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Selected>> {
        Items::select_context_items(&self.0, target, selection, elsewhere, caller)
    }

    fn selected_items<'a>(
        &'a self,
        space: &'a Space,
        selection: &'a Selection,
    ) -> BoxFuture<'a, Result<Vec<ItemRef>>> {
        Items::selected_items(&self.0, space, selection)
    }
}
