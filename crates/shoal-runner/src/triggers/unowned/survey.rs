//! What a pass of the `unowned_issue` triggers reads once for all of them:
//! the issues spaces and queued launches work on, the issues spaces'
//! blockers name, and each repository's open issues of a label.
use std::collections::{HashMap, HashSet, hash_map::Entry};

use anyhow::Result;
use shoal_core::triggers::unowned_issue::UnownedIssue;
use shoal_forge::items::list::ListRequests as _;
use shoal_forge_types::{
    ForgeRepo,
    items::{item::Item, link::ItemKind, list::Search, reference::ItemRef},
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};

use crate::{Runner, daemon::Daemon};

pub(super) struct Survey {
    /// The issues a space that is not done links as assigned, or a queued
    /// launch names.
    owned: HashSet<ItemRef>,
    /// The issues spaces' blockers name, with those spaces.
    blocking: HashMap<ItemRef, Vec<SpaceId>>,
    /// The open issues of each label of each repository, as read once.
    labelled: HashMap<(RepositoryId, String), Vec<Item>>,
}

/// An issue a trigger matches while unowned, with what the forge's listing
/// said of it, if one did.
#[derive(Debug, Clone)]
pub(super) struct Candidate {
    pub url: ItemRef,
    pub item: Option<Item>,
    pub blocked_spaces: Vec<SpaceId>,
}

impl Survey {
    pub(super) async fn read(daemon: &dyn Daemon) -> Result<Self> {
        Ok(Self {
            owned: owned(daemon).await?,
            blocking: daemon.blockers().blocking_issues().await?,
            labelled: HashMap::new(),
        })
    }

    /// Whether a space that is not done or a queued launch works on `url`.
    pub(super) fn owns(&self, url: &ItemRef) -> bool {
        self.owned.contains(url)
    }

    /// Read again which issues spaces and queued launches work on, once a
    /// run started a space, whichever issue it started on, so the rest of
    /// the pass starts none on that issue.
    pub(super) async fn read_owners(&mut self, daemon: &dyn Daemon) -> Result<()> {
        self.owned = owned(daemon).await?;
        Ok(())
    }

    /// The issues of `forge`, the forge repository of `repository`, that
    /// `source` matches while unowned.
    pub(super) async fn unowned(
        &mut self,
        runner: &Runner,
        repository: &RepositoryId,
        forge: &ForgeRepo,
        source: &UnownedIssue,
    ) -> Result<Vec<Candidate>> {
        if let Some(label) = &source.label {
            self.list_labelled(runner, repository, forge, label).await?;
        }
        let listed = (source.label.as_ref())
            .map(|label| self.labelled[&(repository.clone(), label.clone())].as_slice());
        let mut unowned: Vec<Candidate> =
            (candidates(listed, source.blocking, &self.blocking, forge).into_iter())
                .filter(|candidate| !self.owns(&candidate.url))
                .collect();
        // Oldest first, so the pass fires in the same order each time.
        unowned.sort_by_key(|candidate| candidate.url.number().get());
        Ok(unowned)
    }

    /// List the open issues of `forge` labelled `label`, unless this pass
    /// did.
    async fn list_labelled(
        &mut self,
        runner: &Runner,
        repository: &RepositoryId,
        forge: &ForgeRepo,
        label: &str,
    ) -> Result<()> {
        let key = (repository.clone(), label.to_owned());
        if let Entry::Vacant(listing) = self.labelled.entry(key) {
            let account = runner.forges.user_account();
            let search = Search::labelled(label);
            listing.insert(forge.list(&account, ItemKind::Issue, &search).await?);
        }
        Ok(())
    }
}

/// The issues a space that is not done links as assigned, or a queued
/// launch starts on.
async fn owned(daemon: &dyn Daemon) -> Result<HashSet<ItemRef>> {
    let mut owned = daemon.assignments().assigned_issues().await?;
    owned.extend(daemon.queue().queued_issues().await?);
    Ok(owned)
}

/// The issues that `listed`, the open issues of the trigger's label, and
/// `blocking`, the issues spaces' blockers name, give for a trigger that
/// matches them and, when `blocks` holds, a blocking one: without a label,
/// each issue of `forge` a blocker names.
pub(super) fn candidates(
    listed: Option<&[Item]>,
    blocks: bool,
    blocking: &HashMap<ItemRef, Vec<SpaceId>>,
    forge: &ForgeRepo,
) -> Vec<Candidate> {
    let blocked = |url: &ItemRef| blocking.get(url).cloned().unwrap_or_default();
    match listed {
        Some(items) => (items.iter())
            .filter(|item| !blocks || blocking.contains_key(&item.url))
            .map(|item| Candidate {
                url: item.url.clone(),
                item: Some(item.clone()),
                blocked_spaces: blocked(&item.url),
            })
            .collect(),
        None => (blocking.keys())
            .filter(|url| url.kind() == ItemKind::Issue.into() && url.belongs_to(forge).is_ok())
            .map(|url| Candidate {
                url: url.clone(),
                item: None,
                blocked_spaces: blocked(url),
            })
            .collect(),
    }
}
