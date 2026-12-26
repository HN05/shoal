use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use anyhow::Result;
use shoal_core::triggers::{
    Source,
    pull_request::{self, Pull, PullRequest},
};
use shoal_daemon_base::claims::Claim;
use shoal_forge_types::{ForgeRepo, items::reference::ItemRef};
use shoal_protocol::triggers::{Fired, RunOrigin};

use super::{Configured, firing::Firing, stamped::Stamped, state};
use crate::{Runner, daemon::Daemon, log, time::UnixTime};
use forge::Listing;

mod forge;

struct Polled<'a> {
    trigger: &'a Configured,
    source: &'a PullRequest,
    forge: ForgeRepo,
}

/// What a poll reads from the forge before it takes the firing claim, so no
/// other firing waits for the forge.
pub(super) struct PullReads {
    forge: ForgeRepo,
    listing: Listing,
}

struct Matched {
    item: ItemRef,
    pull: Pull,
}

impl Runner {
    /// Without the firing claim.
    pub(super) async fn read_pull_requests(
        &self,
        daemon: &dyn Daemon,
        triggers: &[Configured],
    ) -> HashMap<(String, String), Stamped<Result<PullReads>>> {
        let mut read = HashMap::new();
        for trigger in triggers {
            let Source::PullRequest(source) = &trigger.trigger.source else {
                continue;
            };
            if self.paused_now(trigger) {
                continue;
            }
            let reads = self.read_pulls(daemon, trigger, source).await;
            read.insert((trigger.scope(), trigger.name.clone()), reads);
        }
        read
    }

    /// For the triggers `read` holds that did not fire since.
    pub(super) async fn fire_pull_requests(
        &self,
        daemon: &Arc<dyn Daemon>,
        firing: &Claim,
        triggers: &[Configured],
        mut read: HashMap<(String, String), Stamped<Result<PullReads>>>,
        now: UnixTime,
    ) {
        for trigger in triggers {
            let Source::PullRequest(source) = &trigger.trigger.source else {
                continue;
            };
            let Some(reads) = read.remove(&(trigger.scope(), trigger.name.clone())) else {
                continue;
            };
            let Some(reads) = self.fresh(firing, trigger, reads) else {
                continue;
            };
            let fired = async {
                self.fire_active_pulls(daemon, trigger, source, reads?, now)
                    .await
            };
            if let Err(error) = fired.await {
                log!("{} did not fire: {error:#}", trigger.label());
            }
        }
    }

    /// Without the firing claim.
    pub(super) async fn read_pulls(
        &self,
        daemon: &dyn Daemon,
        trigger: &Configured,
        source: &PullRequest,
    ) -> Stamped<Result<PullReads>> {
        let reads = async {
            let polled = self.polled(daemon, trigger, source).await?;
            let listing = self.listed_pulls(&polled).await?;
            Ok(PullReads {
                forge: polled.forge,
                listing,
            })
        };
        self.stamped(trigger, reads).await
    }

    /// Under the firing claim.
    pub(super) async fn fire_pulls_now(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        source: &PullRequest,
        reads: PullReads,
        now: UnixTime,
    ) -> Result<Vec<Fired>> {
        let polled = Polled {
            trigger,
            source,
            forge: reads.forge,
        };
        let mut fired = Vec::new();
        for matched in reads.listing.matched {
            let firing = self.fire_pull(daemon, &polled, matched, RunOrigin::Manual, now);
            fired.extend(firing.await?);
        }
        Ok(fired)
    }

    async fn fire_active_pulls(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        source: &PullRequest,
        reads: PullReads,
        now: UnixTime,
    ) -> Result<()> {
        if self.trigger_state(trigger, now).await?.paused {
            return Ok(());
        }
        let PullReads {
            forge,
            listing: Listing { labelled, matched },
        } = reads;
        let polled = Polled {
            trigger,
            source,
            forge,
        };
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

    /// A taken PR the listing leaves out, as when it closed, is forgotten once
    /// a read shows its label gone or the PR merged. None for a trigger that
    /// keeps its label.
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

    /// The source skips a PR whose key a run holds, unless the trigger consumes
    /// its label, whose duplicate run then removes it. Such a firing takes the
    /// PR's request before it launches, and removes the label once its run took
    /// it. None for a firing the source skipped.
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
            delivery: None,
        };
        let fired = self.fire_trigger(daemon, trigger, firing).await?;
        if source.consume && took_request(&fired) {
            self.consume(polled, &matched).await;
        }
        Ok(Some(fired))
    }

    /// Forgets the PR, so the label's next addition is a request of its own. A
    /// failure leaves the PR kept: the next pass forgets it once it sees the
    /// label gone, and otherwise removes the label again.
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

fn took_request(fired: &Fired) -> bool {
    matches!(fired, Fired::Ran { run } if state::consumptions::took_request(run.outcome))
}

#[cfg(test)]
mod tests;
