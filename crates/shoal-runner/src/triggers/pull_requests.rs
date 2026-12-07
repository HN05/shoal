//! The `pull_request` triggers: each pass reads the open PRs each matches
//! and fires for each, then removes the label of a trigger that consumes
//! it.
use std::sync::Arc;

use anyhow::{Context as _, Result};
use shoal_core::triggers::{
    Source,
    pull_request::{self, Pull, PullRequest},
};
use shoal_forge::items::{
    action::ActionRequests as _, item::ItemRequests as _, list::ListRequests as _,
};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        action::{Action, Edit},
        item::Current,
        link::ItemKind,
        list::Search,
        reference::ItemRef,
    },
};
use shoal_protocol::triggers::{Fired, RunOrigin, RunOutcome};

use super::{
    Configured,
    firing::{Firing, firing_key},
};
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

    /// Fire the trigger for the PR `matched` names, then consume its label
    /// once a run took the request. The source skips a PR whose key a run
    /// holds, unless the trigger consumes its label: a label left after a
    /// crash then fires a duplicate run, which removes it. None for a
    /// firing the source skipped.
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
        // A key that fails to render fails the firing, which records why.
        let key = firing_key(trigger, &input).ok().flatten();
        let held = origin == RunOrigin::Source && !source.consume;
        if held
            && let Some(key) = &key
            && self.key_is_live(trigger, key, now).await?
        {
            return Ok(None);
        }
        let firing = Firing {
            origin,
            input,
            at: now,
            item: Some(item.clone()),
        };
        let fired = self.fire_trigger(daemon, trigger, firing).await?;
        let consumed = source
            .consumed_label(&pull)
            .filter(|_| took_request(&fired));
        if let Some(label) = consumed
            && let Err(error) = self
                .consume(polled, pull.number, label, key.as_deref())
                .await
        {
            log!(
                "{} did not remove {label} from {item}: {error:#}",
                trigger.label()
            );
        }
        Ok(Some(fired))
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

    /// Remove `label` from the PR `number`, then forget the firing's `key`,
    /// so the label's next addition is a request of its own. A crash
    /// before the label goes keeps the key, so the next pass's firing is a
    /// duplicate that only removes it.
    async fn consume(
        &self,
        polled: &Polled<'_>,
        number: u64,
        label: &str,
        key: Option<&str>,
    ) -> Result<()> {
        self.remove_label(&polled.forge, number, label).await?;
        match key {
            Some(key) => self.forget_trigger_key(polled.trigger, key).await,
            None => Ok(()),
        }
    }

    /// Remove `label` from the PR `number` as the agent account.
    async fn remove_label(&self, forge: &ForgeRepo, number: u64, label: &str) -> Result<()> {
        let edit = Edit {
            remove_labels: vec![label.to_owned()],
            ..Edit::default()
        };
        let account = self.forges.agent_account();
        let action = Action::Edit(Box::new(edit));
        forge.apply(&account, ItemKind::Pr, number, &action).await?;
        Ok(())
    }
}

/// Whether `fired` took the PR's request, so its label can go: a run
/// started, continued or queued for it, or one had already. A run that
/// failed or was skipped leaves the label, and the next pass fires again.
fn took_request(fired: &Fired) -> bool {
    match fired {
        Fired::Ran { run } => match run.outcome {
            RunOutcome::Started
            | RunOutcome::Continued
            | RunOutcome::Queued
            | RunOutcome::Duplicate => true,
            RunOutcome::Skipped | RunOutcome::Failed => false,
        },
        Fired::Dropped { .. } => false,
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
