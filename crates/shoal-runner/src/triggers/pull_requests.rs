//! The `pull_request` triggers: each pass reads the open PRs each matches
//! and fires for each, then removes the label of a trigger that consumes
//! it.
use std::{collections::HashSet, sync::Arc};

use anyhow::Result;
use shoal_core::triggers::{
    Source,
    pull_request::{self, Pull, PullRequest},
};
use shoal_forge_types::{ForgeRepo, items::reference::ItemRef};
use shoal_protocol::triggers::{Fired, RunOrigin};

use super::{Configured, firing::Firing, state};
use crate::{Runner, daemon::Daemon, log, time::UnixTime};
use forge::Listing;

mod forge;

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
    /// each PR it matches, unless a run holds it.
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
        for matched in self.listed_pulls(&polled).await?.matched {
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
        let Listing { labelled, matched } = self.listed_pulls(&polled).await?;
        let taken = self.taken_requests(&polled, labelled).await?;
        for matched in matched {
            match taken.contains(&matched.item) {
                // A run took this addition of the label, which is left.
                true => self.consume(&polled, &matched).await,
                false => {
                    (self.fire_pull(daemon, &polled, matched, RunOrigin::Source, now)).await?;
                }
            }
        }
        Ok(())
    }

    /// The PRs of `labelled`, which carry the label a trigger consumes,
    /// whose request it took. A taken PR the listing leaves out, as when it
    /// closed, is forgotten once a read shows its label gone or the PR
    /// merged. None for a trigger that keeps its label.
    async fn taken_requests(
        &self,
        polled: &Polled<'_>,
        labelled: HashSet<ItemRef>,
    ) -> Result<HashSet<ItemRef>> {
        if !polled.source.consume {
            return Ok(HashSet::new());
        }
        let (scope, name) = (polled.trigger.scope(), polled.trigger.name.clone());
        let taken = state::consumptions::taken(&self.store.state(), &scope, &name);
        let (listed, unlisted): (HashSet<_>, HashSet<_>) =
            taken.into_iter().partition(|url| labelled.contains(url));
        for url in unlisted {
            if self.label_gone(polled, &url).await {
                self.forget_taken(polled.trigger, &url).await?;
            }
        }
        Ok(listed)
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
    /// whose key a run holds, unless the trigger consumes its label, whose
    /// duplicate run then removes it. Such a firing takes the PR's request
    /// before it launches, and removes the label once its run took it. None
    /// for a firing the source skipped.
    async fn fire_pull(
        &self,
        daemon: &Arc<dyn Daemon>,
        polled: &Polled<'_>,
        matched: Matched,
        origin: RunOrigin,
        now: UnixTime,
    ) -> Result<Option<Fired>> {
        let (trigger, source) = (polled.trigger, polled.source);
        let input = pull_request::input(&trigger.name, source, &matched.pull);
        let held = origin == RunOrigin::Source && !source.consume;
        if held && self.input_key_is_live(trigger, &input, now).await? {
            return Ok(None);
        }
        let firing = Firing {
            origin,
            input,
            at: now,
            item: Some(matched.item.clone()),
            consumes: source.consume,
        };
        let fired = self.fire_trigger(daemon, trigger, firing).await?;
        if source.consume && took_request(&fired) {
            self.consume(polled, &matched).await;
        }
        Ok(Some(fired))
    }

    /// Remove the label the trigger consumes from the PR `matched` names,
    /// then forget the PR, so the label's next addition is a request of its
    /// own. A failure leaves the PR kept: the next pass forgets it once it
    /// sees the label gone, and otherwise removes the label again.
    async fn consume(&self, polled: &Polled<'_>, matched: &Matched) {
        let Some(label) = polled.source.consumed_label(&matched.pull) else {
            return;
        };
        let removed = self.remove_label(&polled.forge, matched.pull.number, label);
        let ended = match removed.await {
            Ok(()) => self.forget_taken(polled.trigger, &matched.item).await,
            Err(error) => Err(error),
        };
        if let Err(error) = ended {
            let (trigger, item) = (polled.trigger.label(), &matched.item);
            log!("{trigger} did not remove {label} from {item}: {error:#}");
        }
    }

    /// Forget the PR `item`, whose label `trigger` removed.
    async fn forget_taken(&self, trigger: &Configured, item: &ItemRef) -> Result<()> {
        let (scope, name, item) = (trigger.scope(), trigger.name.clone(), item.clone());
        self.store
            .write(move |tx| {
                state::consumptions::forget(tx, &scope, &name, &item);
                Ok(())
            })
            .await
    }
}

/// Whether `fired` is a run that took the PR's request.
fn took_request(fired: &Fired) -> bool {
    matches!(fired, Fired::Ran { run } if state::consumptions::took_request(run.outcome))
}

#[cfg(test)]
mod tests;
