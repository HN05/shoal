use std::collections::{HashMap, HashSet};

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
    owned: HashSet<ItemRef>,
    blocking: HashMap<ItemRef, Vec<SpaceId>>,
}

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
        })
    }

    pub(super) fn owns(&self, url: &ItemRef) -> bool {
        self.owned.contains(url)
    }

    /// Read after a run started a space, so the rest of the pass starts none on
    /// the issue that run started on.
    pub(super) async fn read_owners(&mut self, daemon: &dyn Daemon) -> Result<()> {
        self.owned = owned(daemon).await?;
        Ok(())
    }

    /// `listed` holds the open issues the source's label lists, if it names
    /// one.
    pub(super) fn unowned(
        &self,
        listed: Option<&[Item]>,
        forge: &ForgeRepo,
        source: &UnownedIssue,
    ) -> Vec<Candidate> {
        let mut unowned: Vec<Candidate> =
            (candidates(listed, source.blocking, &self.blocking, forge).into_iter())
                .filter(|candidate| !self.owns(&candidate.url))
                .collect();
        // Oldest first, so the pass fires in the same order each time.
        unowned.sort_by_key(|candidate| candidate.url.number().get());
        unowned
    }
}

/// The forge's issues a pass reads before it takes the firing claim, each
/// listing once.
#[derive(Default)]
pub(super) struct Listings(HashMap<(RepositoryId, String), Vec<Item>>);

impl Listings {
    pub(super) async fn labelled(
        &mut self,
        runner: &Runner,
        repository: &RepositoryId,
        forge: &ForgeRepo,
        label: &str,
    ) -> Result<Vec<Item>> {
        let key = (repository.clone(), label.to_owned());
        if let Some(listed) = self.0.get(&key) {
            return Ok(listed.clone());
        }
        let account = runner.forges.user_account();
        let search = Search::labelled(label);
        let listed = forge.list(&account, ItemKind::Issue, &search).await?;
        self.0.insert(key, listed.clone());
        Ok(listed)
    }
}

async fn owned(daemon: &dyn Daemon) -> Result<HashSet<ItemRef>> {
    let mut owned = daemon.assignments().owned_issues().await?;
    owned.extend(daemon.queue().queued_issues().await?);
    Ok(owned)
}

/// A trigger without a label takes each issue of `forge` a blocker names.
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
