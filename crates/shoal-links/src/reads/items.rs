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
