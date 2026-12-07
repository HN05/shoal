//! The `pull_request` triggers: each pass reads the open PRs each matches
//! and fires for each, then removes the label of a trigger that consumes
//! it.
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use anyhow::Result;
use shoal_core::triggers::{
    Source,
    pull_request::{self, Pull, PullRequest},
};
use shoal_forge_types::{ForgeRepo, items::reference::ItemRef};
use shoal_protocol::triggers::{Fired, RunOrigin};

use super::{Configured, firing::Firing, state};
use crate::{Runner, daemon::Daemon, log, time::UnixTime};
use consuming::Step;

mod consuming;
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
        let matched = self.matched_pulls(&polled).await?;
        let steps = self.consuming_steps(&polled, &matched).await?;
        for matched in matched {
            match steps.get(&matched.item).copied().unwrap_or(Step::Fire) {
                Step::Fire => {
                    (self.fire_pull(daemon, &polled, matched, RunOrigin::Source, now)).await?;
                }
                Step::Remove => self.consume(&polled, &matched).await,
            }
        }
        Ok(())
    }

    /// What the pass does for each of the PRs `matched`, which carry the
    /// label a trigger consumes: fire, or only remove a label a run took.
    /// Those whose label went are forgotten first. None for a trigger
    /// that keeps its label.
    async fn consuming_steps(
        &self,
        polled: &Polled<'_>,
        matched: &[Matched],
    ) -> Result<HashMap<ItemRef, Step>> {
        if !polled.source.consume {
            return Ok(HashMap::new());
        }
        let (scope, name) = (polled.trigger.scope(), polled.trigger.name.clone());
        let labelled: HashSet<_> = matched.iter().map(|matched| matched.item.clone()).collect();
        let (consuming, runs) = self
            .store
            .write(move |tx| {
                let consuming = consuming::settle(tx, &scope, &name, &labelled)?;
                Ok((consuming, state::runs(tx, &scope, &name)?))
            })
            .await?;
        Ok((matched.iter())
            .map(|matched| {
                let since = consuming.get(&matched.item).copied();
                (
                    matched.item.clone(),
                    consuming::step(&matched.item, since, &runs),
                )
            })
            .collect())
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
    /// duplicate run then removes it. Such a trigger records the PR before
    /// it fires, and removes the label once a run took the request. None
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
        if source.consume {
            self.begin_consuming(trigger, &matched.item, now).await?;
        }
        let firing = Firing {
            origin,
            input,
            at: now,
            item: Some(matched.item.clone()),
        };
        let fired = self.fire_trigger(daemon, trigger, firing).await?;
        if source.consume && took_request(&fired) {
            self.consume(polled, &matched).await;
        }
        Ok(Some(fired))
    }

    /// Record that `trigger` consumes the label of the PR `item` from `now`
    /// on: a crash after its run is recorded then leaves the label for the
    /// next pass to remove without firing again.
    async fn begin_consuming(
        &self,
        trigger: &Configured,
        item: &ItemRef,
        now: UnixTime,
    ) -> Result<()> {
        let (scope, name, item) = (trigger.scope(), trigger.name.clone(), item.clone());
        self.store
            .write(move |tx| consuming::begin(tx, &scope, &name, &item, now))
            .await
    }

    /// Remove the label the trigger consumes from the PR `matched` names,
    /// then forget the PR, so the label's next addition is a request of its
    /// own. A failure leaves the PR recorded: the next pass forgets it once
    /// the label is gone, and otherwise removes the label again.
    async fn consume(&self, polled: &Polled<'_>, matched: &Matched) {
        let Some(label) = polled.source.consumed_label(&matched.pull) else {
            return;
        };
        let removed = self.remove_label(&polled.forge, matched.pull.number, label);
        let ended = match removed.await {
            Ok(()) => self.end_consuming(polled.trigger, &matched.item).await,
            Err(error) => Err(error),
        };
        if let Err(error) = ended {
            let (trigger, item) = (polled.trigger.label(), &matched.item);
            log!("{trigger} did not remove {label} from {item}: {error:#}");
        }
    }

    /// Forget the PR `item`, whose label `trigger` removed.
    async fn end_consuming(&self, trigger: &Configured, item: &ItemRef) -> Result<()> {
        let (scope, name, item) = (trigger.scope(), trigger.name.clone(), item.clone());
        self.store
            .write(move |tx| consuming::end(tx, &scope, &name, &item))
            .await
    }
}

/// Whether `fired` is a run that took the PR's request.
fn took_request(fired: &Fired) -> bool {
    matches!(fired, Fired::Ran { run } if consuming::took_request(run.outcome))
}

#[cfg(test)]
mod tests;
