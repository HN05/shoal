//! The PRs a space assigns, as its PR watch record names them.
use shoal_store::among::Among;
use shoal_store::{Key, State, Write, tree::OwnAgents};
use std::collections::HashSet;
use std::sync::Arc;

use crate::{Links, assignment::Origin, daemon::Daemon, follow_ups::FollowUps, space::LinkSpace};
use anyhow::{Context, Result, ensure};
use shoal_core::refusal::{Reason, Refusal};
use shoal_daemon_base::events::{self, EventKind};
use shoal_daemon_base::signals::Wake;
use shoal_daemon_base::workspace_heads::current_head;
use shoal_forge::RepoRequests;
use shoal_forge_types::items::{
    link::ItemKind,
    reference::{ItemInput, ItemRef},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    links::pr::{Action, Registration, RegistrationKind},
    model::Relation,
    space_names::SpaceSelector,
};

pub mod record;
pub mod titles;

use record::{RegistrationWriter, StoredRegistration};

/// The PRs the space `id` watches; an unreadable registration watches none.
pub fn watched_prs(state: &State, id: &SpaceId) -> Vec<ItemRef> {
    let registration = record::stored(state, id).and_then(|stored| stored.read().ok());
    watched_urls(registration.as_ref()).to_vec()
}

/// Refuses an unreadable registration.
pub fn registration(state: &State, id: &SpaceId) -> anyhow::Result<Option<Registration>> {
    record::stored(state, id)
        .map(StoredRegistration::read)
        .transpose()
}

/// The spaces that record a PR registration, readable or not.
pub fn registered(state: &State) -> impl Iterator<Item = SpaceId> {
    record::all(state).map(|stored| stored.space_id().clone())
}

/// The spaces `among` covers that record a PR registration, readable or
/// not.
pub fn registered_among(state: &State, among: &Among) -> HashSet<SpaceId> {
    (among.ids().iter())
        .filter(|id| record::stored(state, id).is_some())
        .cloned()
        .collect()
}

/// The PRs `registration` watches, none without one.
pub fn watched_urls(registration: Option<&Registration>) -> &[ItemRef] {
    match registration {
        Some(Registration {
            kind: RegistrationKind::Watch { urls, .. },
            ..
        }) => urls,
        _ => &[],
    }
}

/// How a new PR watch is checked before it is recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchCheck {
    /// Look the PR up with the user's login.
    Lookup,
    /// The caller just read the PR from the forge with the workspace branch as
    /// its head, so a lookup that could fail now must not leave it unlinked.
    Known(Origin),
}

impl WatchCheck {
    fn origin(self) -> Origin {
        match self {
            Self::Lookup => Origin::Existing,
            Self::Known(origin) => origin,
        }
    }
}

/// A space's PR registration replacing its previous one, with the title
/// the caller knows of the PR it watches.
pub struct RegistrationChange {
    origin: Origin,
    registration: Option<Registration>,
    pub added: Vec<ItemRef>,
    removed: Vec<ItemRef>,
    title: Option<(ItemRef, String)>,
}

impl RegistrationChange {
    pub fn new(
        origin: Origin,
        previous: Option<&Registration>,
        registration: Option<Registration>,
        title: Option<(ItemRef, String)>,
    ) -> Self {
        let before = watched_urls(previous);
        let after = watched_urls(registration.as_ref());
        let added = after
            .iter()
            .filter(|url| !before.contains(url))
            .cloned()
            .collect();
        let removed = before
            .iter()
            .filter(|url| !after.contains(url))
            .cloned()
            .collect();
        Self {
            origin,
            registration,
            added,
            removed,
            title,
        }
    }

    /// Store the registration within the caller's transaction. A dropped watch
    /// takes its replay cursors, review mark and title with it, an added one
    /// replaces the PR's opened or related link, and every watch added or
    /// dropped is journaled as an assigned PR link change. A title the caller
    /// knows replaces the recorded one.
    fn apply(&self, links: &Links, db: &Write<'_>, id: &SpaceId) -> anyhow::Result<()> {
        links.forget_assigned(db, id, ItemKind::Pr, &self.removed)?;
        titles::forget(db, id, &self.removed);
        store_registration(db, id, self.registration.as_ref());
        for url in &self.added {
            links.drop_recorded_for_assignment(db, id, url.url())?;
            events::record_link(
                db,
                id,
                EventKind::Linked,
                Relation::Assigned,
                ItemKind::Pr,
                url.url(),
            )?;
        }
        if let Some((url, title)) = &self.title {
            titles::record(db, id, url.url(), title);
        }
        Ok(())
    }
}

/// Keep `registration` as the space's PR registration, or none.
pub fn store_registration(tx: &Write<'_>, id: &SpaceId, registration: Option<&Registration>) {
    let writer = RegistrationWriter::new();
    match registration {
        Some(registration) => tx.put(&writer, StoredRegistration::of(id, registration)),
        None => {
            tx.remove(&writer, &Key::new(id.as_str()));
        }
    }
}

/// Link each PR the space `id` assigns as related instead, in the caller's
/// transaction, for a workspace whose work no longer completes them, such as
/// one that took a branch of its own at a fork PR's head. Each keeps its
/// title and watch cursor, as an assignment keeps a related link's.
pub fn relate_assigned(
    records: &dyn crate::daemon::Records,
    db: &Write<'_>,
    id: &SpaceId,
) -> anyhow::Result<()> {
    let state = db.state();
    let urls = watched_urls(registration(&state, id)?.as_ref()).to_vec();
    if urls.is_empty() {
        return Ok(());
    }
    let mut titles = titles::of_space(&state, id);
    store_registration(db, id, None);
    titles::forget(db, id, &urls);
    let strings: Vec<String> = urls.iter().map(ToString::to_string).collect();
    records.ready_marks().forget_ready_marks(db, id, &strings)?;
    for url in &urls {
        crate::assignment::pending::forget(db, id, url.url());
        let kind = ItemKind::Pr;
        events::record_link(
            db,
            id,
            EventKind::Unlinked,
            Relation::Assigned,
            kind,
            url.url(),
        )?;
        let title = titles.remove(url.url());
        let related = Relation::Related;
        crate::records::insert_recorded(db, id, related, kind.into(), url.url(), title.as_deref())?;
    }
    Ok(())
}

/// Replace the space's PR registration with `registration`, if it still
/// has one.
pub fn update_registration(tx: &Write<'_>, id: &SpaceId, registration: &Registration) {
    if record::stored(&tx.state(), id).is_some() {
        store_registration(tx, id, Some(registration));
    }
}

impl Links {
    /// Change the PR registration of the space `selector` names under its
    /// item claim, as [`Self::set_pr_gated`] does.
    pub async fn set_pr(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        action: Action,
    ) -> Result<()> {
        let id = self.link_space(daemon, selector).await?.id.to_owned();
        let _claim = self.claims.space_items([&id]).await?;
        let space = self.link_space(daemon, &SpaceSelector::id(&id)).await?;
        self.set_pr_gated(daemon, &space, action, WatchCheck::Lookup)
            .await
    }

    /// Change the PR registration of `space` by `action`, for a caller
    /// already holding the space's item claim.
    pub async fn set_pr_gated(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        action: Action,
        check: WatchCheck,
    ) -> Result<()> {
        if !matches!(action, Action::Clear | Action::Unwatch { .. }) {
            daemon.spaces().verify_space(space).await?;
        }
        let previous = match self.pr_registration(&space.id) {
            Ok(previous) => previous,
            Err(_) if matches!(action, Action::Clear) => None,
            Err(error) => return Err(error),
        };
        let (kind, titled) = match action {
            Action::Clear => (None, None),
            Action::Unwatch { url } => {
                let kind = (self.without_pr_watch(space.origin_path(), &space.id, url)).await?;
                (kind, None)
            }
            Action::Watch { url, title } => {
                let (kind, url) = self.with_pr_watch(space, url, check).await?;
                (Some(kind), title.map(|title| (url, title)))
            }
            Action::Acknowledge => (Some(self.merge_acknowledgement(daemon, space).await?), None),
        };
        let change = RegistrationChange::new(
            check.origin(),
            previous.as_ref(),
            kind.map(|kind| Registration { kind, error: None }),
            titled,
        );
        let agents = if change.added.is_empty() || change.origin == Origin::Created {
            OwnAgents::default()
        } else {
            daemon.agents().own_agents().await?
        };
        let (id, links) = (space.id.to_owned(), self.clone());
        let follow_ups = (self.store)
            .write(move |tx| links.record_change(tx, &id, change, &agents))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    /// The acknowledgement that the branch of `space`'s worktree merged at
    /// its HEAD; a space without a worktree has no branch of its own.
    async fn merge_acknowledgement(
        &self,
        daemon: &dyn Daemon,
        space: &LinkSpace,
    ) -> Result<RegistrationKind> {
        let workspace = (space.to_workspace()).with_context(|| {
            format!("{} has no branch whose merge it acknowledges", space.space)
        })?;
        // Unlike a PR link, an acknowledgement serves only cleanup, so refuse
        // it while PR cleanup is off.
        ensure!(
            daemon
                .settings()
                .workspace_settings(&workspace)
                .await?
                .cleanup
                .pr
                .enabled,
            "PR cleanup is disabled by [cleanup.pr] enabled = false"
        );
        let head = current_head(&workspace).await?;
        Ok(RegistrationKind::Acknowledgement { head })
    }

    /// The space's PR watches with the PR `input` names among them, and
    /// that PR.
    async fn with_pr_watch(
        &self,
        space: &LinkSpace,
        input: ItemInput,
        check: WatchCheck,
    ) -> Result<(RegistrationKind, ItemRef)> {
        let (forge, url) = self.pr_forge(space.origin_path(), &input).await?;
        // Refuse a PR the forge cannot read, or a missing login, before it is
        // recorded.
        if check == WatchCheck::Lookup {
            forge
                .merged_commits(&self.forges.user_account(), url.pull()?)
                .await?;
        }
        let kind = self.adding_pr_watch(&space.id, url.clone()).await?;
        Ok((kind, url))
    }

    /// The PR watches of the space `id` with `url` among them.
    async fn adding_pr_watch(&self, id: &SpaceId, url: ItemRef) -> Result<RegistrationKind> {
        let (mut urls, mut merged_head) = match self.pr_registration(id)? {
            Some(Registration {
                kind: RegistrationKind::Watch { urls, merged_head },
                ..
            }) => (urls, merged_head),
            _ => (Vec::new(), None),
        };
        if !urls.contains(&url) {
            urls.push(url);
            merged_head = None;
        }
        Ok(RegistrationKind::Watch { urls, merged_head })
    }

    /// The PR watches of the space `id` without the PR `input` names in the
    /// repository whose origin `checkout` has, which must be watched.
    async fn without_pr_watch(
        &self,
        checkout: &std::path::Path,
        id: &SpaceId,
        input: ItemInput,
    ) -> Result<Option<RegistrationKind>> {
        let (_, url) = self.pr_forge(checkout, &input).await?;
        let Some(Registration {
            kind:
                RegistrationKind::Watch {
                    mut urls,
                    merged_head,
                },
            ..
        }) = self.pr_registration(id)?
        else {
            return Err(Refusal::new(Reason::NotFound, format!("PR is not watched: {url}")).into());
        };
        ensure!(
            urls.contains(&url),
            Refusal::new(Reason::NotFound, format!("PR is not watched: {url}"))
        );
        urls.retain(|watched| watched != &url);
        Ok((!urls.is_empty()).then_some(RegistrationKind::Watch { urls, merged_head }))
    }

    /// Refuses an unreadable registration.
    pub fn pr_registration(&self, id: &SpaceId) -> anyhow::Result<Option<Registration>> {
        registration(&self.store.state(), id)
    }

    /// Apply `change` to the PR registration of the space `id` in a transaction
    /// that finds it ready: a removed space has no registration to change, and
    /// writing one would outlive it. The watches of the PRs it adds start,
    /// and cleanup reads the registration.
    pub fn record_change(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        change: RegistrationChange,
        agents: &OwnAgents,
    ) -> anyhow::Result<FollowUps> {
        shoal_store::require_ready_space(&tx.state(), id)?;
        change.apply(self, tx, id)?;
        let assignments = change.origin.record(tx, id, change.added, true, agents);
        Ok(FollowUps::wake(Wake::Cleanup).and(assignments))
    }
}

#[cfg(test)]
mod tests;
