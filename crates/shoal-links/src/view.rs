//! The issues and PRs `shoal view` shows, with the logs of failed checks.
use anyhow::Result;
use shoal_daemon_base::callers::{Caller, Requester};
use shoal_daemon_base::forge_access::ForgeAccess;
use shoal_forge::{
    activity::view::ViewRequests, ci::checks::CheckRequests, transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo,
    activity::view::ItemView,
    items::{
        link::{LinkKind, Selection},
        reference::{ItemInput, ItemRef},
    },
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::{Actor, SelectedItem},
    protocol::{ItemContext, RepoTarget},
    views::{IssueWorkers, Viewed},
};

use crate::{
    Links, daemon::Daemon, issue::workers::Claimant, place::Place, space::LinkSpace,
    target::ForgeTarget,
};

impl Links {
    /// The items `selection` names in the `target` repository, each issue
    /// and PR among them read as the account of `caller`, a scoped caller's
    /// agent account or the user's own logins, in selection order.
    pub async fn view_items(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        selection: &Selection,
        comments: bool,
        caller: Option<&Caller>,
    ) -> Result<Viewed> {
        let account = self.forges.account(caller.actor());
        let viewer = viewing_space(daemon, target, caller).await?;
        let target = (self.selection_target(daemon, target, selection, true, caller)).await?;
        let items = (self.view_selection(daemon, &target, selection, &account)).await?;
        let workers = (self.viewed_workers(daemon, viewer.as_ref(), &items)).await?;
        // Nothing to read, so no forge is needed, as for a local repository.
        let views = if items.iter().any(|item| item.kind().item().is_some()) {
            let read = (target.forge()?, &account, caller);
            self.item_views(read, &items, comments).await
        } else {
            Vec::new()
        };
        Ok(Viewed {
            items,
            views,
            workers,
        })
    }

    /// Each issue and PR among `items` as the forge of the request reports
    /// it now, read as `account`, with the logs of its failed checks.
    async fn item_views(
        &self,
        (forge, account, caller): (&ForgeRepo, &Account, Option<&Caller>),
        items: &[SelectedItem],
        comments: bool,
    ) -> Vec<ItemView> {
        let mut views = read_views(&self.forges, forge, account, items, comments).await;
        let logs = self.log_account(forge, caller);
        (forge.read_failed_logs(logs.as_ref().unwrap_or(account), &mut views)).await;
        views
    }

    /// The account failed logs are read as in `forge` when it is not the
    /// reading one: the agent account, whose token is the reading one's for
    /// a scoped caller and the user's without one of its own.
    fn log_account(&self, forge: &ForgeRepo, caller: Option<&Caller>) -> Option<Account> {
        let forges = &self.config.current().machine.forges;
        let own_token = caller.actor() == Actor::User && forges.has_agent_token(&forge.host);
        own_token.then(|| self.forges.agent_account())
    }

    /// The other spaces that work each issue among `items`, besides those on
    /// the ancestor line of `viewer`, the space the view comes from.
    pub(crate) async fn viewed_workers(
        &self,
        daemon: &dyn Daemon,
        viewer: Option<&SpaceId>,
        items: &[SelectedItem],
    ) -> Result<Vec<IssueWorkers>> {
        let claimant = match viewer {
            Some(id) => Claimant::Space(id),
            None => Claimant::Below(None),
        };
        let mut viewed = Vec::new();
        for item in items.iter().filter(|item| item.kind() == LinkKind::Issue) {
            let workers = (self.issue_workers(daemon, &item.url, claimant)).await?;
            if !workers.is_empty() {
                let url = item.url.clone();
                viewed.push(IssueWorkers { url, workers });
            }
        }
        Ok(viewed)
    }

    /// The items `selection` names in `target`: in a space's own
    /// repository, where it may name linked ones and a number takes the
    /// kind of the linked item with it, otherwise the one its number or URL
    /// names.
    async fn view_selection(
        &self,
        daemon: &dyn Daemon,
        target: &ForgeTarget,
        selection: &Selection,
        account: &Account,
    ) -> Result<Vec<SelectedItem>> {
        let selection = match target.own_place().and_then(Place::space) {
            Some(space) => (self.classify_number(space, selection, account)).await?,
            None => selection.clone(),
        };
        (self.target_selection(daemon, target, &selection, true, account)).await
    }

    /// `selection` with the kind of a number selected without one: the kind
    /// of the item with that number linked to the space under any relation,
    /// otherwise the kind the forge reports for it.
    async fn classify_number(
        &self,
        space: &LinkSpace,
        selection: &Selection,
        account: &Account,
    ) -> Result<Selection> {
        let (None, Some(ItemInput::Number(number))) = (selection.kind, &selection.input) else {
            return Ok(selection.clone());
        };
        let kind = (self.space_number_kind(space, *number, account)).await?;
        Ok(Selection {
            kind: Some(kind),
            input: selection.input.clone(),
        })
    }
}

/// The space a view comes from: the one `target` names, else `caller`'s,
/// since a chat without a repository of its own reads another's in that
/// repository's checkout; none for the user outside a space.
async fn viewing_space(
    daemon: &dyn Daemon,
    target: &RepoTarget,
    caller: Option<&Caller>,
) -> Result<Option<SpaceId>> {
    match &target.context {
        Some(ItemContext::Space { space, .. }) => Ok(Some(daemon.spaces().space(space).await?.id)),
        _ => Ok(caller.map(|caller| caller.space_id.clone())),
    }
}

/// Each issue and PR among `items` as the forge reports it now, in
/// selection order; one that cannot be read records why.
async fn read_views(
    forges: &ForgeAccess,
    own: &ForgeRepo,
    account: &Account,
    items: &[SelectedItem],
    comments: bool,
) -> Vec<ItemView> {
    futures_util::future::join_all(items.iter().filter_map(|item| {
        let kind = item.kind().item()?;
        Some(async move {
            match viewed_item_forge(forges, own, &item.url).await {
                Ok(forge) => forge.view(account, kind, &item.url, comments).await,
                Err(error) => ItemView {
                    url: item.url.clone(),
                    kind,
                    details: None,
                    check_logs: Vec::new(),
                    errors: vec![format!("{error:#}")],
                },
            }
        })
    }))
    .await
}

/// The repository `item` is in: `own`, the one the view reads in, or the
/// other one its URL names.
async fn viewed_item_forge(
    forges: &ForgeAccess,
    own: &ForgeRepo,
    item: &ItemRef,
) -> Result<ForgeRepo> {
    if item.repository() == own {
        return Ok(own.clone());
    }
    forges.item_forge(item).await
}

#[cfg(test)]
mod tests;
