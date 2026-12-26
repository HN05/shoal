use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use anyhow::{Context as _, Result};
use shoal_core::triggers::{
    Source,
    input::Input,
    unowned_issue::{self, Matched, UnownedIssue},
};
use shoal_daemon_base::claims::Claim;
use shoal_forge::items::item::ItemRequests as _;
use shoal_forge_types::{
    ForgeRepo,
    items::{
        item::{Item, ItemState},
        link::ItemKind,
        reference::ItemRef,
    },
};
use shoal_protocol::triggers::{Fired, PendingIssue, RunOrigin, RunOutcome};

use super::{Configured, firing::Firing, stamped::Stamped};
use crate::{Runner, daemon::Daemon, log, time::UnixTime};

pub(crate) mod clock;
mod survey;

use clock::Tracked;
use survey::{Candidate, Listings, Survey};

struct Watching<'a> {
    trigger: &'a Configured,
    source: &'a UnownedIssue,
    reads: IssueReads,
}

/// What a poll reads from the forge before it takes the firing claim, so no
/// other firing waits for the forge.
pub(super) struct IssueReads {
    forge: ForgeRepo,
    /// The open issues the trigger's label lists, if it names one.
    listed: Option<Vec<Item>>,
    /// The issues of the candidates a label lists none of, by the candidates
    /// the reads found due; None for one that closed.
    issues: HashMap<ItemRef, Result<Option<Item>>>,
}

/// Which candidates the reads read, of those no listing shows.
#[derive(Clone, Copy)]
enum Reading {
    DueBy(UnixTime),
    Every,
}

impl Runner {
    /// Without the firing claim.
    pub(super) async fn read_unowned_issues(
        &self,
        daemon: &dyn Daemon,
        triggers: &[Configured],
        now: UnixTime,
    ) -> HashMap<(String, String), Stamped<Result<IssueReads>>> {
        // Read once for every trigger, and only when one is active.
        let (mut survey, mut listings) = (None, Listings::default());
        let mut read = HashMap::new();
        for trigger in triggers {
            let Source::UnownedIssue(source) = &trigger.trigger.source else {
                continue;
            };
            if self.paused_now(trigger) {
                continue;
            }
            let reads = async {
                let survey = match &mut survey {
                    Some(survey) => survey,
                    None => survey.insert(Survey::read(daemon).await?),
                };
                let reading = Reading::DueBy(now);
                (self.read_issues(daemon, (trigger, source), survey, &mut listings, reading)).await
            };
            let reads = self.stamped(trigger, reads).await;
            read.insert((trigger.scope(), trigger.name.clone()), reads);
        }
        read
    }

    /// For the triggers `read` holds that did not fire since.
    pub(super) async fn fire_unowned_issues(
        &self,
        daemon: &Arc<dyn Daemon>,
        firing: &Claim,
        triggers: &[Configured],
        mut read: HashMap<(String, String), Stamped<Result<IssueReads>>>,
        now: UnixTime,
    ) {
        let mut survey = None;
        for trigger in triggers {
            let Source::UnownedIssue(source) = &trigger.trigger.source else {
                continue;
            };
            let Some(reads) = read.remove(&(trigger.scope(), trigger.name.clone())) else {
                continue;
            };
            let Some(reads) = self.fresh(firing, trigger, reads) else {
                continue;
            };
            let fired = async {
                let watching = Watching {
                    trigger,
                    source,
                    reads: reads?,
                };
                self.fire_due_issues(daemon, watching, &mut survey, now)
                    .await
            };
            if let Err(error) = fired.await {
                log!("{} did not fire: {error:#}", trigger.label());
            }
        }
    }

    /// Without the firing claim.
    pub(super) async fn read_unowned_now(
        &self,
        daemon: &dyn Daemon,
        trigger: &Configured,
        source: &UnownedIssue,
    ) -> Stamped<Result<IssueReads>> {
        let reads = async {
            let survey = Survey::read(daemon).await?;
            let mut listings = Listings::default();
            let reading = Reading::Every;
            (self.read_issues(daemon, (trigger, source), &survey, &mut listings, reading)).await
        };
        self.stamped(trigger, reads).await
    }

    /// Under the firing claim.
    pub(super) async fn fire_unowned_now(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        source: &UnownedIssue,
        reads: IssueReads,
        now: UnixTime,
    ) -> Result<Vec<Fired>> {
        let mut survey = Survey::read(&**daemon).await?;
        let mut watching = Watching {
            trigger,
            source,
            reads,
        };
        let mut fired = Vec::new();
        for issue in self.track(&watching, &survey, now).await? {
            let origin = RunOrigin::Manual;
            let firing =
                self.fire_unless_owned(daemon, &mut watching, &mut survey, issue, origin, now);
            fired.extend(firing.await?);
        }
        Ok(fired)
    }

    pub(super) async fn pending_issues(
        &self,
        trigger: &Configured,
        source: &UnownedIssue,
    ) -> Result<Vec<PendingIssue>> {
        let (scope, name) = (trigger.scope(), trigger.name.clone());
        let tracked = clock::tracked(&self.store.state(), &scope, &name);
        Ok((tracked.into_iter())
            .map(|tracked| PendingIssue {
                due_at: due_at(source, &tracked),
                url: tracked.url,
                unowned_since: tracked.unowned_since,
            })
            .collect())
    }

    /// The clocks as the store has them now, so a candidate not yet tracked
    /// counts as unowned from `now` on.
    async fn read_issues(
        &self,
        daemon: &dyn Daemon,
        (trigger, source): (&Configured, &UnownedIssue),
        survey: &Survey,
        listings: &mut Listings,
        reading: Reading,
    ) -> Result<IssueReads> {
        let (repository, forge) = self.polled_repository(daemon, trigger).await?;
        let listed = match &source.label {
            Some(label) => Some(listings.labelled(self, &repository, &forge, label).await?),
            None => None,
        };
        let (scope, name) = (trigger.scope(), trigger.name.clone());
        let tracked = clock::tracked(&self.store.state(), &scope, &name);
        let mut issues = HashMap::new();
        for candidate in survey.unowned(listed.as_deref(), &forge, source) {
            let read = match reading {
                Reading::Every => true,
                Reading::DueBy(now) => {
                    let found = tracked.iter().find(|tracked| tracked.url == candidate.url);
                    let tracked = found.cloned().unwrap_or_else(|| Tracked {
                        url: candidate.url.clone(),
                        unowned_since: now,
                        held_until: None,
                    });
                    due_at(source, &tracked) <= now
                }
            };
            if candidate.item.is_none() && read {
                let issue = self.read_issue(&forge, &candidate.url).await;
                issues.insert(candidate.url, issue);
            }
        }
        Ok(IssueReads {
            forge,
            listed,
            issues,
        })
    }

    /// None once the issue closed.
    async fn read_issue(&self, forge: &ForgeRepo, url: &ItemRef) -> Result<Option<Item>> {
        let account = self.forges.user_account();
        let read = forge.read(&account, ItemKind::Issue, url.number().get());
        let item = read.await.with_context(|| format!("read {url}"))?.item;
        Ok((item.state == ItemState::Open).then_some(item))
    }

    async fn fire_due_issues(
        &self,
        daemon: &Arc<dyn Daemon>,
        mut watching: Watching<'_>,
        survey: &mut Option<Survey>,
        now: UnixTime,
    ) -> Result<()> {
        if self.trigger_state(watching.trigger, now).await?.paused {
            return Ok(());
        }
        let survey = match survey {
            Some(survey) => survey,
            None => survey.insert(Survey::read(&**daemon).await?),
        };
        for issue in self.track(&watching, survey, now).await? {
            if due_at(watching.source, &issue.1) <= now {
                let origin = RunOrigin::Source;
                (self.fire_unless_owned(daemon, &mut watching, survey, issue, origin, now)).await?;
            }
        }
        Ok(())
    }

    /// A started run may take any issue, so the owners are read again after
    /// one.
    async fn fire_unless_owned(
        &self,
        daemon: &Arc<dyn Daemon>,
        watching: &mut Watching<'_>,
        survey: &mut Survey,
        (candidate, tracked): (Candidate, Tracked),
        origin: RunOrigin,
        now: UnixTime,
    ) -> Result<Option<Fired>> {
        if survey.owns(&candidate.url) {
            return Ok(None);
        }
        let fired = (self.fire_issue(daemon, watching, candidate, &tracked, origin, now)).await?;
        if let Some(Fired::Ran { run }) = &fired
            && run.outcome == RunOutcome::Started
        {
            survey.read_owners(&**daemon).await?;
        }
        Ok(fired)
    }

    /// The clock starts for a new issue and goes for one no longer among them.
    async fn track(
        &self,
        watching: &Watching<'_>,
        survey: &Survey,
        now: UnixTime,
    ) -> Result<Vec<(Candidate, Tracked)>> {
        let reads = &watching.reads;
        let candidates = survey.unowned(reads.listed.as_deref(), &reads.forge, watching.source);
        let matched: HashSet<ItemRef> = (candidates.iter()).map(|c| c.url.clone()).collect();
        let (scope, name) = (watching.trigger.scope(), watching.trigger.name.clone());
        let tracked = self
            .store
            .write(move |tx| Ok(clock::track(tx, &scope, &name, &matched, now)))
            .await?;
        Ok((candidates.into_iter())
            .filter_map(|candidate| {
                let found = tracked.iter().find(|tracked| tracked.url == candidate.url);
                found.cloned().map(|tracked| (candidate, tracked))
            })
            .collect())
    }

    /// Holds the issue's next firing for the key window after a run, and for
    /// the delay after the filter dropped it or the issue could not be read,
    /// which fails only this issue's firing. None when the issue closed
    /// meanwhile, or the reads left it for the next poll.
    async fn fire_issue(
        &self,
        daemon: &Arc<dyn Daemon>,
        watching: &mut Watching<'_>,
        candidate: Candidate,
        tracked: &Tracked,
        origin: RunOrigin,
        now: UnixTime,
    ) -> Result<Option<Fired>> {
        let url = tracked.url.clone();
        let firing = |input| Firing {
            origin,
            input,
            at: now,
            item: Some(url.clone()),
            consumes: false,
            delivery: None,
        };
        let (trigger, delay) = (watching.trigger, watching.source.delay);
        let (fired, held) = match watching.matched(candidate, tracked) {
            Ok(None) => return Ok(None),
            Ok(Some(matched)) => {
                let input = unowned_issue::input(&trigger.name, &matched);
                let fired = self.fire_trigger(daemon, trigger, firing(input)).await?;
                let held = match &fired {
                    Fired::Ran { .. } => trigger.trigger.key_window,
                    Fired::Dropped { .. } => delay,
                };
                (fired, held)
            }
            Err(error) => {
                let failed = firing(Input::default());
                (self.fail_firing(trigger, &failed, error).await?, delay)
            }
        };
        let until = now + held.duration();
        let (scope, name) = (watching.trigger.scope(), watching.trigger.name.clone());
        self.store
            .write(move |tx| {
                clock::hold(tx, &scope, &name, &url, until);
                Ok(())
            })
            .await?;
        Ok(Some(fired))
    }
}

impl Watching<'_> {
    /// None once the issue closed, or when the reads left it out, as for an
    /// issue that became a blocker since.
    fn matched(&mut self, candidate: Candidate, tracked: &Tracked) -> Result<Option<Matched>> {
        let item = match candidate.item {
            Some(item) => item,
            None => match self.reads.issues.remove(&candidate.url) {
                Some(read) => match read? {
                    Some(item) => item,
                    None => return Ok(None),
                },
                None => return Ok(None),
            },
        };
        Ok(Some(Matched {
            number: item.number,
            url: item.url.to_string(),
            title: item.title,
            labels: item.labels,
            blocked_spaces: candidate.blocked_spaces,
            unowned_since: tracked.unowned_since,
        }))
    }
}

fn due_at(source: &UnownedIssue, tracked: &Tracked) -> UnixTime {
    let delayed = tracked.unowned_since + source.delay.duration();
    tracked.held_until.map_or(delayed, |held| held.max(delayed))
}

#[cfg(test)]
mod tests;
