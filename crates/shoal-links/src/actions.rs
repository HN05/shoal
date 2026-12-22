mod accounts;
mod created;
pub(crate) mod issue_blockers;
mod open_issue;
mod opening;
mod sub_issues;

use anyhow::{Context, Result};
use shoal_core::config::Effective;
use shoal_daemon_base::{
    callers::{Caller, Requester},
    claims::Claim,
    events,
};
use shoal_forge::{
    conventions,
    items::{
        action::{ActionRequests, Sent},
        item::ItemRequests,
    },
    transport::account::Account,
    updates::Edited,
};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        action::{Action, Edit},
        change::ItemChange,
        item::{Item, ItemState, Opened},
        link::ItemKind,
        reference::{ItemInput, ItemRef},
    },
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    agent::Agent,
    links::OpenOutcome,
    model::{Actor, ReviewMark},
    protocol::RepoTarget,
};

use crate::{
    Links,
    daemon::Daemon,
    forges,
    place::{Access, Place},
    space::LinkSpace,
    target::ForgeTarget,
    wait::changes::OwnChange,
};

pub trait OpenOutcomeExt {
    fn opened(opened: Opened) -> Self;
}

impl OpenOutcomeExt for OpenOutcome {
    fn opened(opened: Opened) -> Self {
        Self::Opened(Box::new(opened))
    }
}

#[derive(Default)]
pub struct IssueOptions<'a> {
    pub link: bool,
    pub blockers: &'a [ItemInput],
}

#[derive(Debug, Clone, Default)]
pub struct Proposer {
    pub agent: Option<Agent>,
}

pub async fn proposer(daemon: &dyn Daemon, caller: &Caller) -> Proposer {
    let agent = match caller.execution_id() {
        Some(execution) => daemon.agents().agent_of(execution).await,
        None => None,
    };
    Proposer { agent }
}

impl Links {
    pub async fn item_action(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        kind: ItemKind,
        input: Option<ItemInput>,
        action: Action,
        caller: &Caller,
    ) -> Result<Item> {
        if changes_merge(&action) {
            let merged = self.merge_pull(daemon, target, input, action, caller);
            return Ok(merged.await?.item);
        }
        action.validate(kind)?;
        let targeted = self.target_item(daemon, target, input, kind, Access::Change, caller);
        let (target, item) = targeted.await?;
        let mut action = action;
        configure_merge(daemon, target.own_place(), &mut action).await?;
        (self.targeted_item_action(daemon, &target, kind, &item, action, caller)).await
    }

    pub(crate) async fn targeted_item_action(
        &self,
        daemon: &dyn Daemon,
        target: &ForgeTarget,
        kind: ItemKind,
        item: &ItemRef,
        action: Action,
        caller: &Caller,
    ) -> Result<Item> {
        let rewrites_body = matches!(&action, Action::Edit(edit) if edit.rewrites_body());
        let _claims = self.claim_item_action(target, item, rewrites_body).await?;
        (self.apply_item_action(daemon, target, kind, item, action, caller)).await
    }

    /// Shoal's own sections of the body rewrite it too. A caller that reads
    /// the body to rewrite it holds the claims from before that read.
    pub(crate) async fn claim_item_action(
        &self,
        target: &ForgeTarget,
        item: &ItemRef,
        rewrites_body: bool,
    ) -> Result<Vec<Claim>> {
        let mut claims = Vec::new();
        if let Some(Place::Space(space)) = target.own_place() {
            // Held from before the change, so a poll that observes it
            // records it after the cursors that take it as the space's own
            // know it.
            claims.push(self.claim_change_items(&space.id, &[]).await?);
        }
        if rewrites_body {
            claims.push(self.claims.item_body(&item.identity()).await?);
        }
        Ok(claims)
    }

    /// The caller holds the claims [`Self::claim_item_action`] takes.
    pub(crate) async fn apply_item_action(
        &self,
        daemon: &dyn Daemon,
        target: &ForgeTarget,
        kind: ItemKind,
        item: &ItemRef,
        action: Action,
        caller: &Caller,
    ) -> Result<Item> {
        let forge = target.forge()?;
        match target.own_place() {
            Some(Place::Space(space)) => {
                let acted =
                    self.space_item_action(daemon, space, forge, kind, item, action, caller);
                acted.await
            }
            place => {
                let repository = place.map(Place::repository_id);
                (self.user_item_action(daemon, repository, forge, kind, item, action)).await
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the action and the item it acts on, beside the daemon and its caller"
    )]
    async fn space_item_action(
        &self,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        forge: &ForgeRepo,
        kind: ItemKind,
        item: &ItemRef,
        action: Action,
        caller: &Caller,
    ) -> Result<Item> {
        let (number, url) = (item.number().get(), item.to_string());
        let account = match caller.actor() {
            Actor::User if users_decision(&action) => self.forges.user_account(),
            Actor::Agent if has_verdict(&action) => self.forges.review_account(),
            Actor::User | Actor::Agent => self.forges.agent_account(),
        };
        let target = Target { kind, number, url };
        let item = self
            .apply_own(daemon, &space.id, forge, &account, target, &action, caller)
            .await?;
        sync_after_merge(daemon, space.repository_id(), &action, &item);
        Ok(item)
    }

    async fn user_item_action(
        &self,
        daemon: &dyn Daemon,
        repository: Option<&RepositoryId>,
        forge: &ForgeRepo,
        kind: ItemKind,
        item: &ItemRef,
        action: Action,
    ) -> Result<Item> {
        let number = item.number().get();
        let changed = forge
            .apply(&self.forges.user_account(), kind, number, &action)
            .await
            .with_context(|| format!("could not {} {item}", action.verb()))?
            .item;
        if let Some(repository) = repository {
            sync_after_merge(daemon, repository, &action, &changed);
        }
        Ok(changed)
    }

    /// Holding them all from before the change keeps a poll from recording
    /// it first, whichever agents start or stop meanwhile.
    pub async fn claim_change_items(&self, id: &SpaceId, others: &[&SpaceId]) -> Result<Claim> {
        let owned = id.to_owned();
        let subtree = shoal_store::tree::subtree(&self.store.state(), &owned);
        let ids = subtree.iter().chain(others.iter().copied());
        self.claims.space_items(ids).await
    }

    /// The caller holds the claim [`Self::claim_change_items`] takes for the
    /// space.
    pub async fn set_draft(
        &self,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        urls: &[ItemRef],
        draft: bool,
    ) -> Result<()> {
        if urls.is_empty() {
            return Ok(());
        }
        let forge = forges::of_space(&self.forges, space).await?;
        let account = self.forges.agent_account();
        let action = Action::edit(Edit {
            draft: Some(draft),
            ..Edit::default()
        });
        for url in urls {
            url.belongs_to(&forge)?;
            let (number, url) = (url.pull()?, url.to_string());
            let item = forge.read(&account, ItemKind::Pr, number.get()).await?.item;
            let pending = item.state == ItemState::Open
                && item.pr.as_ref().is_some_and(|pr| pr.draft != draft);
            if pending {
                let target = Target {
                    kind: ItemKind::Pr,
                    number: number.get(),
                    url,
                };
                (self.apply_own(
                    daemon,
                    &space.id,
                    &forge,
                    &account,
                    target,
                    &action,
                    Caller::root(),
                ))
                .await?;
            }
        }
        Ok(())
    }

    /// Its description was checked when Shoal opened it, so only its labels
    /// are.
    pub async fn check_conventions(
        &self,
        space: &LinkSpace,
        settings: &Effective,
        marks: &mut [ReviewMark],
    ) {
        let Ok(forge) = forges::of_space(&self.forges, space).await else {
            return;
        };
        let account = self.forges.agent_account();
        for mark in marks {
            let Some(item) = marked_item(&forge, &account, mark).await else {
                continue;
            };
            let required = required_labels(settings, item.kind);
            mark.warnings =
                conventions::warnings(&forge, &account, space.origin_path(), &item, None, required)
                    .await;
        }
    }

    /// The caller holds the claim [`Self::claim_change_items`] takes for the
    /// workspace.
    #[expect(
        clippy::too_many_arguments,
        reason = "the action, its item and its account, beside the daemon and its caller"
    )]
    pub async fn apply_own(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        forge: &ForgeRepo,
        account: &Account,
        target: Target,
        action: &Action,
        caller: &Caller,
    ) -> Result<Item> {
        let acted = match forge
            .apply(account, target.kind, target.number, action)
            .await
        {
            Ok(acted) => acted,
            Err(error) => {
                let error = error.context(format!("could not {} {}", action.verb(), target.url));
                let failed = self.record_failed_post(daemon, id, target, action, caller, error);
                return Err(failed.await);
            }
        };
        let changed_draft = acted.edited.changed_draft();
        let own = Own {
            state: own_state(action).then_some(acted.item.state),
            authored: own_posts(action, caller, acted.authored),
            edited: own_edits(action, acted.edited),
        };
        self.record_own_action(daemon, id, target, action.name(), own)
            .await
            .map_err(|error| shoal_forge::items::action::after_send(error, true))?;
        if changed_draft {
            daemon.progress().request_publication(id);
        }
        Ok(acted.item)
    }

    pub async fn record_space_edit(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        item: &ItemRef,
        edited: Edited,
    ) -> Result<()> {
        let Some(kind) = item.kind().item() else {
            return Ok(());
        };
        let target = Target {
            kind,
            number: item.number().get(),
            url: item.to_string(),
        };
        let own = Own {
            state: None,
            authored: Vec::new(),
            edited,
        };
        (self.record_own_action(daemon, id, target, ItemChange::Edit, own)).await
    }

    async fn record_failed_post(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        target: Target,
        action: &Action,
        caller: &Caller,
        error: anyhow::Error,
    ) -> anyhow::Error {
        let Some(authored) = error
            .downcast_ref::<Sent>()
            .map(|sent| own_posts(action, caller, sent.authored.clone()))
            .filter(|authored| !authored.is_empty())
        else {
            return error;
        };
        let own = Own {
            state: None,
            authored,
            edited: Edited::default(),
        };
        match (self.record_own_action(daemon, id, target, action.name(), own)).await {
            Ok(()) => error,
            Err(recording) => error.context(format!(
                "recording what was posted also failed: {recording:#}"
            )),
        }
    }

    async fn record_own_action(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        target: Target,
        name: ItemChange,
        own: Own,
    ) -> Result<()> {
        let id = id.to_owned();
        let (agents, records) = (daemon.agents().own_agents().await?, self.records.clone());
        let Target { kind, url, .. } = target;
        let Own {
            state,
            authored,
            edited,
        } = own;
        self.store
            .write(move |tx| {
                events::record_item(tx, &id, kind, &url, name)?;
                let change = OwnChange {
                    url: &url,
                    authored,
                    state,
                    edited,
                };
                crate::wait::activity::record_received_change(&*records, tx, &id, change, &agents)
            })
            .await
    }
}

pub async fn configure_merge(
    daemon: &dyn Daemon,
    place: Option<&Place>,
    action: &mut Action,
) -> Result<()> {
    if !action.merges() {
        return Ok(());
    }
    let settings = match place {
        Some(Place::Space(space)) => daemon.settings().acting_settings(space).await?,
        Some(place) => {
            daemon
                .settings()
                .repository_settings(place.repository_id())
                .await?
        }
        None => daemon.settings().settings_in(None).await?,
    };
    if let Some(method) = settings.merge.method {
        action.default_merge_method(method);
    }
    Ok(())
}

fn sync_after_merge(
    daemon: &dyn Daemon,
    repository_id: &RepositoryId,
    action: &Action,
    item: &Item,
) {
    if action.merges() && item.state == ItemState::Merged {
        daemon.repositories().request_sync(repository_id);
    }
}

#[derive(Clone)]
pub struct Target {
    pub kind: ItemKind,
    pub number: u64,
    pub url: String,
}

struct Own {
    state: Option<ItemState>,
    authored: Vec<String>,
    edited: Edited,
}

/// Merging is the user's decision, which the agent still hears about.
fn own_state(action: &Action) -> bool {
    matches!(action, Action::Close | Action::Reopen)
}

fn users_decision(action: &Action) -> bool {
    changes_merge(action) || has_verdict(action)
}

/// A merge, an automatic merge or its cancellation, which a merge queue
/// takes instead of the forge.
pub fn changes_merge(action: &Action) -> bool {
    matches!(
        action,
        Action::Merge { .. } | Action::AutoMerge { .. } | Action::CancelAutoMerge
    )
}

fn has_verdict(action: &Action) -> bool {
    matches!(action, Action::Review(review) if review.has_verdict())
}

fn own_posts(action: &Action, caller: &Caller, authored: Vec<String>) -> Vec<String> {
    if !caller.decides_as_agent() && users_decision(action) {
        Vec::new()
    } else {
        authored
    }
}

/// What another action's reads show changed is someone else's change.
fn own_edits(action: &Action, edited: Edited) -> Edited {
    if matches!(action, Action::Edit(_)) {
        edited
    } else {
        Edited::default()
    }
}

async fn marked_item(forge: &ForgeRepo, account: &Account, mark: &ReviewMark) -> Option<Item> {
    let (kind, url) = (mark.kind?, mark.url.as_ref()?);
    url.belongs_to(forge).ok()?;
    let number = url.number().get();
    Some(forge.read(account, kind, number).await.ok()?.item)
}

pub fn required_labels(settings: &Effective, kind: ItemKind) -> &[String] {
    match kind {
        ItemKind::Issue => &settings.issue.required_labels,
        ItemKind::Pr => &settings.pr.required_labels,
    }
}

#[cfg(test)]
mod tests;
