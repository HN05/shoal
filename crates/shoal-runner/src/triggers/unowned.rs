//! The `unowned_issue` triggers: each pass finds the issues each matches
//! while no space works on them, keeps when each began to, and fires for
//! those unowned past the trigger's delay.
use std::{collections::HashSet, sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use shoal_core::triggers::{
    Source,
    input::Input,
    unowned_issue::{self, Matched, UnownedIssue},
};
use shoal_forge::items::item::ItemRequests as _;
use shoal_forge_types::{
    ForgeRepo,
    items::{item::ItemState, link::ItemKind, reference::ItemRef},
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::triggers::{Fired, PendingIssue, RunOrigin, RunOutcome};

use super::{Configured, firing::Firing};
use crate::{Runner, daemon::Daemon, log, time::UnixTime};

pub(super) mod clock;
mod survey;

use clock::Tracked;
use survey::{Candidate, Survey};

/// How often a pass reads which issues the triggers match.
pub(super) const INTERVAL: Duration = Duration::from_secs(60);

/// An `unowned_issue` trigger with what it matches in.
struct Watching<'a> {
    trigger: &'a Configured,
    source: &'a UnownedIssue,
    repository: RepositoryId,
    forge: ForgeRepo,
}

impl Runner {
    /// Fire each of `triggers` that is an active `unowned_issue` trigger
    /// for each issue it matched while unowned through its delay, unless a
    /// firing for the issue holds it.
    pub(super) async fn fire_unowned_issues(
        &self,
        daemon: &Arc<dyn Daemon>,
        triggers: &[Configured],
        now: UnixTime,
    ) {
        // Read once for every trigger, and only when one is active.
        let mut survey = None;
        for trigger in triggers {
            let Source::UnownedIssue(source) = &trigger.trigger.source else {
                continue;
            };
            let fired = self.fire_due_issues(daemon, trigger, source, &mut survey, now);
            if let Err(error) = fired.await {
                log!("{} did not fire: {error:#}", trigger.label());
            }
        }
    }

    /// Fire `trigger` now for every issue it matches while unowned,
    /// whatever its delay and holds, as `shoal trigger run` does.
    pub(super) async fn fire_unowned_now(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        source: &UnownedIssue,
        now: UnixTime,
    ) -> Result<Vec<Fired>> {
        let mut survey = Survey::read(&**daemon).await?;
        let watching = self.watching(&**daemon, trigger, source).await?;
        let mut fired = Vec::new();
        for issue in self.track(&watching, &mut survey, now).await? {
            let origin = RunOrigin::Manual;
            let firing = self.fire_unless_owned(daemon, &watching, &mut survey, issue, origin, now);
            fired.extend(firing.await?);
        }
        Ok(fired)
    }

    /// The issues `trigger` matched while unowned at its last pass, with
    /// when it fires for each.
    pub(super) async fn pending_issues(
        &self,
        trigger: &Configured,
        source: &UnownedIssue,
    ) -> Result<Vec<PendingIssue>> {
        let (scope, name) = (trigger.scope(), trigger.name.clone());
        let tracked = self
            .store
            .read(move |db| clock::tracked(db, &scope, &name))
            .await?;
        Ok((tracked.into_iter())
            .map(|tracked| PendingIssue {
                due_at: due_at(source, &tracked),
                url: tracked.url,
                unowned_since: tracked.unowned_since,
            })
            .collect())
    }

    /// Fire `trigger`, unless it is paused, for each issue whose delay and
    /// hold ended, reading `survey` first when no trigger before it did.
    async fn fire_due_issues(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        source: &UnownedIssue,
        survey: &mut Option<Survey>,
        now: UnixTime,
    ) -> Result<()> {
        if self.trigger_state(trigger, now).await?.paused {
            return Ok(());
        }
        let survey = match survey {
            Some(survey) => survey,
            None => survey.insert(Survey::read(&**daemon).await?),
        };
        let watching = self.watching(&**daemon, trigger, source).await?;
        for issue in self.track(&watching, survey, now).await? {
            if due_at(source, &issue.1) <= now {
                let origin = RunOrigin::Source;
                (self.fire_unless_owned(daemon, &watching, survey, issue, origin, now)).await?;
            }
        }
        Ok(())
    }

    /// Fire for the issue `candidate` and `tracked` name, unless a run
    /// earlier in the pass started a space that works on it. A started run
    /// may take any issue, so the owners are read again after one.
    async fn fire_unless_owned(
        &self,
        daemon: &Arc<dyn Daemon>,
        watching: &Watching<'_>,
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

    /// The issues `watching` matches while unowned, each with its clock,
    /// which starts for a new one and goes for one no longer among them.
    async fn track(
        &self,
        watching: &Watching<'_>,
        survey: &mut Survey,
        now: UnixTime,
    ) -> Result<Vec<(Candidate, Tracked)>> {
        let candidates =
            (survey.unowned(self, &watching.repository, &watching.forge, watching.source)).await?;
        let matched: HashSet<ItemRef> = (candidates.iter()).map(|c| c.url.clone()).collect();
        let (scope, name) = (watching.trigger.scope(), watching.trigger.name.clone());
        let tracked = self
            .store
            .write(move |tx| clock::track(tx, &scope, &name, &matched, now))
            .await?;
        Ok((candidates.into_iter())
            .filter_map(|candidate| {
                let found = tracked.iter().find(|tracked| tracked.url == candidate.url);
                found.cloned().map(|tracked| (candidate, tracked))
            })
            .collect())
    }

    /// Fire the trigger for `candidate`, an issue it matched while unowned
    /// as `tracked` says, then hold its next firing for the issue: for the
    /// key window after a run, for the delay after the filter dropped it or
    /// the issue could not be read, which fails only this issue's firing.
    /// None when the issue closed meanwhile.
    async fn fire_issue(
        &self,
        daemon: &Arc<dyn Daemon>,
        watching: &Watching<'_>,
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
            issue: Some(url.clone()),
        };
        let (trigger, delay) = (watching.trigger, watching.source.delay);
        let (fired, held) = match self.matched(watching, candidate, tracked).await {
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
            .write(move |tx| clock::hold(tx, &scope, &name, &url, until))
            .await?;
        Ok(Some(fired))
    }

    /// What the input of a firing for `candidate` names: the listing's
    /// issue, else the issue as the forge reads it now, none once closed.
    async fn matched(
        &self,
        watching: &Watching<'_>,
        candidate: Candidate,
        tracked: &Tracked,
    ) -> Result<Option<Matched>> {
        let item = match candidate.item {
            Some(item) => item,
            None => {
                let account = self.forges.user_account();
                let number = candidate.url.number().get();
                let read = watching.forge.read(&account, ItemKind::Issue, number);
                let item = read
                    .await
                    .with_context(|| format!("read {}", candidate.url))?
                    .item;
                if item.state != ItemState::Open {
                    return Ok(None);
                }
                item
            }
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

    /// `trigger`'s source with the repository whose issues it matches: a
    /// repository's own, or the one a global trigger names.
    async fn watching<'a>(
        &self,
        daemon: &dyn Daemon,
        trigger: &'a Configured,
        source: &'a UnownedIssue,
    ) -> Result<Watching<'a>> {
        let repository = match (
            &trigger.repository,
            trigger.trigger.launch.static_repository(),
        ) {
            (Some(repository), _) => daemon.repositories().repository(repository).await?,
            (None, Some(named)) => daemon.repositories().named_repository(&named).await?,
            (None, None) => anyhow::bail!("names no repository whose issues it matches"),
        };
        let forge = self.forges.checkout_forge(&repository).await?;
        Ok(Watching {
            trigger,
            source,
            repository: repository.id,
            forge,
        })
    }
}

/// When a trigger whose source is `source` fires for the issue `tracked`
/// names: once it has been unowned for the delay, and no firing holds it.
fn due_at(source: &UnownedIssue, tracked: &Tracked) -> UnixTime {
    let delayed = tracked.unowned_since + source.delay.duration();
    tracked.held_until.map_or(delayed, |held| held.max(delayed))
}

#[cfg(test)]
mod tests;
