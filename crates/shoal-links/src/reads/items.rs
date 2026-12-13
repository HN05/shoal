//! Reads of single issues and PRs, and of what a selection or a bare number
//! names.
use anyhow::{Context, Result};
use shoal_daemon_base::callers::{Caller, Requester};
use shoal_forge::{
    RepoRequests,
    activity::status::StatusRequests,
    capability::CapabilityRequests,
    items::{
        commits::CommitRequests,
        dependency::DependencyRequests,
        issue::IssueRequests,
        item::ItemRequests,
        pull_diff::PullDiffRequests,
        review::{reviewers::ReviewerRequests, thread::ThreadRequests},
    },
    transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo, PullRequest,
    activity::{status::PrStatus, view::ListedCommits},
    capability::Capability,
    items::{
        issue::IssueDetails,
        link::{ItemKind, LinkKind, Selection},
        reference::{ItemInput, ItemRef},
        review::{reviewers::Reviewer, thread::Thread},
    },
    numbers::CommentId,
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    model::{Selected, SelectedItem},
    progress::Blocker,
    protocol::{ItemContext, RepoTarget},
};

use crate::{
    Links,
    daemon::Daemon,
    forges,
    place::{Access, Place},
    space::LinkSpace,
    target::{ForgeTarget, NOTHING_LINKED},
};

impl Links {
    /// The items `selection` names in the `target` repository: in a space's
    /// own, where it may name linked ones, or elsewhere, where only a number
    /// or URL selects one and a number without a kind takes the one the
    /// forge reports for it. With `elsewhere`, an issue, PR or CI run URL of
    /// another repository selects that item.
    pub async fn select_context_items(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        selection: &Selection,
        elsewhere: bool,
        caller: &Caller,
    ) -> Result<Selected> {
        let account = self.forges.account(caller.actor());
        let target = (self.selection_target(daemon, target, selection, elsewhere, caller)).await?;
        let items =
            (self.target_selection(daemon, &target, selection, elsewhere, &account)).await?;
        let path = (target.origin.as_ref()).map(|place| place.origin_path().to_owned());
        Ok(Selected { path, items })
    }

    /// The repository `target` names for reading what `selection` names,
    /// which with `elsewhere` may be another repository by its URL.
    pub async fn selection_target(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        selection: &Selection,
        elsewhere: bool,
        caller: &Caller,
    ) -> Result<ForgeTarget> {
        let named = match (&selection.input, elsewhere) {
            (Some(input), true) => forges::of_input(&self.forges, input).await?,
            _ => None,
        };
        (self.forge_target(daemon, target, named, Access::Read, caller)).await
    }

    /// The items `selection` names in `target`: in a space's own
    /// repository, where it may name linked ones, otherwise the one its
    /// number or URL names.
    pub async fn target_selection(
        &self,
        daemon: &dyn Daemon,
        target: &ForgeTarget,
        selection: &Selection,
        elsewhere: bool,
        account: &Account,
    ) -> Result<Vec<SelectedItem>> {
        match target.own_place().and_then(Place::space) {
            Some(space) => Ok(daemon
                .spaces()
                .select_items(space, selection, elsewhere)
                .await?
                .items),
            None => Ok(vec![
                unlinked_item(target.forge()?, selection, account).await?,
            ]),
        }
    }

    /// The kind of the item numbered `number` in the `target` repository:
    /// in a space's own, that of the linked item with that number,
    /// otherwise the kind the forge reports for it.
    pub async fn number_kind(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        number: u64,
        caller: &Caller,
    ) -> Result<LinkKind> {
        let account = self.forges.account(caller.actor());
        let target = (self.forge_target(daemon, target, None, Access::Read, caller)).await?;
        match target.own_place().and_then(Place::space) {
            Some(space) => self.space_number_kind(space, number, &account).await,
            None => Ok(target.forge()?.item_kind(&account, number).await?.into()),
        }
    }

    /// The kind of the item numbered `number` linked to `space` under any
    /// relation, otherwise the kind the forge reports for it.
    pub async fn space_number_kind(
        &self,
        space: &LinkSpace,
        number: u64,
        account: &Account,
    ) -> Result<LinkKind> {
        match linked_kind(space, number).await? {
            Some(kind) => Ok(kind),
            None => Ok((forges::of_space(&self.forges, space).await?)
                .item_kind(account, number)
                .await?
                .into()),
        }
    }

    /// The open issue `item` names in the repository of `context`, by
    /// number or URL, or with `closed` one in any state.
    pub async fn issue_details(
        &self,
        daemon: &dyn Daemon,
        context: &ItemContext,
        item: &ItemInput,
        closed: bool,
        caller: &Caller,
    ) -> Result<IssueDetails> {
        let forge = self.context_forge(daemon, context).await?;
        let issue = ItemRef::in_repository(&forge, LinkKind::Issue, item)?;
        forge
            .read_issue(&self.forges.account(caller.actor()), &issue, closed)
            .await
    }

    /// The open items the forge records as blocking the issue `item` names
    /// in the repository of `context`, by number or URL.
    pub async fn issue_blockers(
        &self,
        daemon: &dyn Daemon,
        context: &ItemContext,
        item: &ItemInput,
        caller: &Caller,
    ) -> Result<Vec<Blocker>> {
        let forge = self.context_forge(daemon, context).await?;
        let issue = ItemRef::in_repository(&forge, LinkKind::Issue, item)?;
        let account = self.forges.account(caller.actor());
        let blockers = forge.open_issue_blockers(&account, issue.issue()?).await?;
        Ok(blockers.into_iter().map(Blocker::from).collect())
    }

    /// The PR `item` names in the repository of `context`, with where its
    /// head is.
    pub async fn pull_request(
        &self,
        daemon: &dyn Daemon,
        context: &ItemContext,
        item: &ItemInput,
        caller: &Caller,
    ) -> Result<PullRequest> {
        let read = self.context_pull_request(daemon, context, item, caller);
        Ok(read.await?.1)
    }

    /// The state, checks and review of the PR `item` names in the
    /// repository of `context`, as `caller` reads them. A lookup that fails
    /// stays on the status.
    pub async fn pr_status(
        &self,
        daemon: &dyn Daemon,
        context: &ItemContext,
        item: &ItemInput,
        caller: &Caller,
    ) -> Result<PrStatus> {
        let place = self.place(daemon, context, Access::Read).await?;
        let forge = place.forge(&self.forges).await?;
        let pull = ItemRef::in_repository(&forge, LinkKind::Pr, item)?;
        let account = self.forges.account(caller.actor());
        Ok(forge.pr_status(&account, &pull).await)
    }

    /// The PR `item` names in the repository of `context`, as `caller`
    /// reads it, with that repository.
    pub async fn context_pull_request(
        &self,
        daemon: &dyn Daemon,
        context: &ItemContext,
        item: &ItemInput,
        caller: &Caller,
    ) -> Result<(RepositoryId, PullRequest)> {
        let place = self.place(daemon, context, Access::Read).await?;
        let forge = place.forge(&self.forges).await?;
        let pull = ItemRef::in_repository(&forge, LinkKind::Pr, item)?;
        let account = self.forges.account(caller.actor());
        let read = forge.pull_request(&account, &pull).await?;
        Ok((place.repository_id().clone(), read))
    }

    /// Who the PR `item` names in the `target` repository, or the space's
    /// linked PR, can ask for a review.
    pub async fn reviewers(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        item: Option<ItemInput>,
        caller: &Caller,
    ) -> Result<Vec<Reviewer>> {
        let read = self.target_item(daemon, target, item, ItemKind::Pr, Access::Read, caller);
        let (target, pull) = read.await?;
        let forge = target.forge()?;
        forge
            .reviewers(&self.forges.account(caller.actor()), pull.pull()?)
            .await
    }

    /// The diff of the PR `item` names in the `target` repository, or of
    /// the space's linked PR, as the forge serves it, read with the
    /// space's account.
    pub async fn pull_diff(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        item: Option<ItemInput>,
        caller: &Caller,
    ) -> Result<Vec<u8>> {
        let read = self.target_item(daemon, target, item, ItemKind::Pr, Access::Read, caller);
        let (target, pull) = read.await?;
        let account = self.target_account(&target, Access::Read, caller);
        target.forge()?.pull_diff(&account, &pull).await
    }

    /// The commits of the PR `item` names in the `target` repository, oldest
    /// first.
    pub async fn pull_commits(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        item: Option<ItemInput>,
        caller: &Caller,
    ) -> Result<ListedCommits> {
        let read = self.target_item(daemon, target, item, ItemKind::Pr, Access::Read, caller);
        let (target, pull) = read.await?;
        let account = self.target_account(&target, Access::Read, caller);
        let number = pull.pull()?;
        (target.forge()?)
            .listed_pull_commits(&account, number)
            .await
    }

    /// The review thread of `comment` on the PR `item` names in the
    /// `target` repository, or on the space's linked PR, refused where the
    /// forge cannot resolve threads.
    pub async fn review_thread(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        item: Option<ItemInput>,
        comment: CommentId,
        caller: &Caller,
    ) -> Result<Thread> {
        let read = self.target_item(daemon, target, item, ItemKind::Pr, Access::Read, caller);
        let (target, pull) = read.await?;
        let forge = target.forge()?;
        forge.require(Capability::ResolveThreads)?;
        forge
            .thread(&self.forges.account(caller.actor()), pull.pull()?, comment)
            .await
    }
}

/// The item `selection` names by number or URL in `forge`, where nothing
/// is linked. A number without a kind takes the one the forge reports
/// for it.
async fn unlinked_item(
    forge: &ForgeRepo,
    selection: &Selection,
    account: &Account,
) -> Result<SelectedItem> {
    let input = selection.input.as_ref().context(NOTHING_LINKED)?;
    let kind = match (selection.kind, input) {
        (Some(kind), _) => kind,
        (None, ItemInput::Number(number)) => forge.item_kind(account, *number).await?.into(),
        (None, ItemInput::Url(item)) => item.kind(),
    };
    Ok(SelectedItem {
        url: ItemRef::in_repository(forge, kind, input)?,
        relations: Vec::new(),
    })
}

/// The kind of the item numbered `number` linked to `space` under any
/// relation.
async fn linked_kind(space: &LinkSpace, number: u64) -> Result<Option<LinkKind>> {
    let linked = Selected {
        path: Some(space.origin_path().to_owned()),
        items: (space.links.items().into_iter())
            .map(|item| SelectedItem {
                url: item.url,
                relations: Vec::new(),
            })
            .collect(),
    };
    // A number names an item of the space's repository; issues opened in
    // another one share its numbers.
    let remote = shoal_git::origin_url(space.origin_path())
        .await?
        .context("item lookup needs an origin remote")?;
    linked.kind_of(&remote, number)
}
