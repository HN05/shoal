//! The `pull_request` triggers: each pass reads the open PRs each matches
//! and fires for each.
use std::sync::Arc;

use anyhow::{Context as _, Result};
use shoal_core::triggers::{
    Source,
    pull_request::{self, Pull, PullRequest},
};
use shoal_forge::items::{item::ItemRequests as _, list::ListRequests as _};
use shoal_forge_types::{
    ForgeRepo,
    items::{item::Current, link::ItemKind, list::Search, reference::ItemRef},
};
use shoal_protocol::triggers::{Fired, RunOrigin};

use super::{Configured, firing::Firing};
use crate::{Runner, daemon::Daemon, log, time::UnixTime};

/// A `pull_request` trigger with the forge repository whose PRs it matches.
struct Polled<'a> {
    trigger: &'a Configured,
    source: &'a PullRequest,
    forge: ForgeRepo,
}

/// An open PR the trigger matches, with the item it names.
struct Matched {
    item: ItemRef,
    pull: Pull,
}

impl Runner {
    /// Fire each of `triggers` that is an active `pull_request` trigger for
    /// each PR it matches, unless a run for the PR's key holds it.
    pub(super) async fn fire_pull_requests(
        &self,
        daemon: &Arc<dyn Daemon>,
        triggers: &[Configured],
        now: UnixTime,
    ) {
        for trigger in triggers {
            let Source::PullRequest(source) = &trigger.trigger.source else {
                continue;
            };
            let fired = self.fire_active_pulls(daemon, trigger, source, now);
            if let Err(error) = fired.await {
                log!("{} did not fire: {error:#}", trigger.label());
            }
        }
    }

    /// Fire `trigger` now for every PR it matches, whatever runs hold, as
    /// `shoal trigger run` does.
    pub(super) async fn fire_pulls_now(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        source: &PullRequest,
        now: UnixTime,
    ) -> Result<Vec<Fired>> {
        let polled = self.polled(&**daemon, trigger, source).await?;
        let mut fired = Vec::new();
        for matched in self.matched_pulls(&polled).await? {
            let firing = self.fire_pull(daemon, &polled, matched, RunOrigin::Manual, now);
            fired.extend(firing.await?);
        }
        Ok(fired)
    }

    /// Fire `trigger`, unless it is paused, for each PR it matches.
    async fn fire_active_pulls(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        source: &PullRequest,
        now: UnixTime,
    ) -> Result<()> {
        if self.trigger_state(trigger, now).await?.paused {
            return Ok(());
        }
        let polled = self.polled(&**daemon, trigger, source).await?;
        for matched in self.matched_pulls(&polled).await? {
            (self.fire_pull(daemon, &polled, matched, RunOrigin::Source, now)).await?;
        }
        Ok(())
    }

    /// `trigger`'s source with the forge repository whose PRs it matches.
    async fn polled<'a>(
        &self,
        daemon: &dyn Daemon,
        trigger: &'a Configured,
        source: &'a PullRequest,
    ) -> Result<Polled<'a>> {
        let (_, forge) = self.polled_repository(daemon, trigger).await?;
        Ok(Polled {
            trigger,
            source,
            forge,
        })
    }

    /// Fire the trigger for the PR `matched` names. The source skips a PR
    /// whose key a run holds. None for a firing the source skipped.
    async fn fire_pull(
        &self,
        daemon: &Arc<dyn Daemon>,
        polled: &Polled<'_>,
        Matched { item, pull }: Matched,
        origin: RunOrigin,
        now: UnixTime,
    ) -> Result<Option<Fired>> {
        let (trigger, source) = (polled.trigger, polled.source);
        let input = pull_request::input(&trigger.name, source, &pull);
        let held = origin == RunOrigin::Source;
        if held && self.input_key_is_live(trigger, &input, now).await? {
            return Ok(None);
        }
        let firing = Firing {
            origin,
            input,
            at: now,
            item: Some(item),
        };
        Ok(Some(self.fire_trigger(daemon, trigger, firing).await?))
    }

    /// The open PRs that `polled` matches, oldest first. A listing shows
    /// labels and drafts, so only the PRs it matches are read for their head
    /// and requested reviewers.
    async fn matched_pulls(&self, polled: &Polled<'_>) -> Result<Vec<Matched>> {
        let (forge, source) = (&polled.forge, polled.source);
        let account = self.forges.user_account();
        let search = match &source.label {
            Some(label) => Search::labelled(label),
            None => Search::every_open(),
        };
        let listed = forge.list(&account, ItemKind::Pr, &search).await?;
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
        Ok(matched)
    }
}

/// The PR `current` reads, as the source matches it.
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

#[cfg(test)]
mod tests;
