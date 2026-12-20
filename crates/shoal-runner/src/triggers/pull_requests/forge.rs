use std::collections::HashSet;

use anyhow::{Context as _, Result};
use shoal_core::triggers::pull_request::Pull;
use shoal_forge::items::{
    action::{ActionRequests as _, Sent},
    item::ItemRequests as _,
    list::ListRequests as _,
};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        action::{Action, Edit},
        item::{Current, ItemState},
        link::ItemKind,
        list::Search,
        reference::ItemRef,
    },
};

use super::{Matched, Polled};
use crate::{Runner, log};

pub(super) struct Listing {
    /// Whether or not they match.
    pub labelled: HashSet<ItemRef>,
    pub matched: Vec<Matched>,
}

impl Runner {
    /// A listing shows labels and drafts, so only the PRs it matches are read
    /// for their head and requested reviewers.
    pub(super) async fn listed_pulls(&self, polled: &Polled<'_>) -> Result<Listing> {
        let (forge, source) = (&polled.forge, polled.source);
        let account = self.forges.user_account();
        let search = match &source.label {
            Some(label) => Search::labelled(label),
            None => Search::every_open(),
        };
        let listed = forge.list(&account, ItemKind::Pr, &search).await?;
        let labelled = (listed.iter())
            .filter(|item| source.carries_label(&item.labels))
            .map(|item| item.url.clone())
            .collect();
        let mut matched = Vec::new();
        for item in listed {
            let draft = item.pr.as_ref().is_some_and(|pr| pr.draft);
            if !source.matches_listed(&item.labels, draft) {
                continue;
            }
            let read = forge.read(&account, ItemKind::Pr, item.number).await;
            match read.and_then(pull_of) {
                Ok(pull) if source.matches(&pull) => matched.push(Matched {
                    item: item.url,
                    pull,
                }),
                Ok(_) => {}
                Err(error) => log!("cannot read {}: {error:#}", item.url),
            }
        }
        // Oldest first, so the pass fires in the same order each time.
        matched.sort_by_key(|matched| matched.pull.number);
        Ok(Listing { labelled, matched })
    }

    /// A PR closed by merging cannot carry the label open again. False when the
    /// PR cannot be read.
    pub(super) async fn label_gone(&self, polled: &Polled<'_>, url: &ItemRef) -> bool {
        let account = self.forges.user_account();
        let read = polled
            .forge
            .read(&account, ItemKind::Pr, url.number().get());
        match read.await {
            Ok(current) => {
                let item = current.item;
                item.state == ItemState::Merged || !polled.source.carries_label(&item.labels)
            }
            Err(error) => {
                log!("cannot read {url}: {error:#}");
                false
            }
        }
    }

    pub(super) async fn remove_label(
        &self,
        forge: &ForgeRepo,
        number: u64,
        label: &str,
    ) -> Result<()> {
        let edit = Edit {
            remove_labels: vec![label.to_owned()],
            ..Edit::default()
        };
        let account = self.forges.agent_account();
        let action = Action::Edit(Box::new(edit));
        match forge.apply(&account, ItemKind::Pr, number, &action).await {
            Ok(_) => Ok(()),
            // The edit's one request succeeded, so the label went; only the
            // read after it failed.
            Err(error) if error.downcast_ref::<Sent>().is_some() => Ok(()),
            Err(error) => Err(error),
        }
    }
}

fn pull_of(current: Current) -> Result<Pull> {
    let item = current.item;
    let pr = item.pr.context("the forge read no PR")?;
    let head_sha = current
        .head_sha
        .context("the forge reported no head commit")?;
    Ok(Pull {
        number: item.number,
        url: item.url.to_string(),
        title: item.title,
        labels: item.labels,
        draft: pr.draft,
        head: pr.head.to_string(),
        head_sha: head_sha.to_string(),
        base: pr.base.to_string(),
        author: current.author,
        requested_reviewers: current.reviewers,
    })
}
