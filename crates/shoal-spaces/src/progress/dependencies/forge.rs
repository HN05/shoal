//! The forge's side of the blockers' dependencies: writing those that
//! blockers wait for, removing those queued, and reading which of those
//! Shoal tied that the forge no longer records. Shoal writes as the agent
//! account, as it adds assignees, and reads as the user. Each change holds
//! the issue's `IssueDependencies` claim, which a watch's poll reads as
//! Shoal's own change under way, and records the change as Shoal's.
use shoal_daemon_base::callers::reach::Question;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{Context as _, Result};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_forge::items::dependency::DependencyRequests;
use shoal_forge::transport::account::Account;
use shoal_forge::updates::Edited;
use shoal_forge_types::items::{
    dependency::{Dependency, Recorded},
    reference::ItemRef,
};
use shoal_forge_types::{ForgeRepo, numbers::IssueNumber};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::progress::DependencyState;
use shoal_store::Write;

use super::removals::{self, Start};
use super::{Outcome, Pair, writes};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::follow_ups::FollowUps;
use crate::progress::{Plan, clearing::blocked_plans, stored, write};
use crate::scope::Caller;
use crate::time::UnixTime;
use shoal_protocol::hub::directory::HubView;

/// An issue's forge, as the account its changes act as.
pub(in crate::progress) struct IssueForge {
    pub issue: ItemRef,
    pub number: IssueNumber,
    pub forge: ForgeRepo,
    pub account: Account,
}

impl IssueForge {
    pub(in crate::progress) async fn dependencies(&self) -> Result<Vec<Dependency>> {
        (self.forge.issue_dependencies(&self.account, self.number)).await
    }
}

impl Spaces {
    /// Write the dependencies blockers wait for, and remove those queued,
    /// which a failed forge request or a crash left; the blocker check
    /// runs it.
    pub async fn sync_dependencies(&self, daemon: &dyn Daemon) -> Result<()> {
        let blocked = self.store.read(blocked_plans).await?;
        let waiting = (blocked.into_iter()).filter(|blocked| {
            (blocked.plan.dependencies()).any(|(_, state)| state == DependencyState::Writing)
        });
        let (mut follow_ups, mut failure) = (FollowUps::default(), None);
        for blocked in waiting {
            let (recorded, written) = self.write_dependencies(daemon, &blocked.space).await;
            follow_ups = follow_ups.and(recorded);
            if let Err(error) = written {
                failure.get_or_insert(error);
            }
        }
        let followed = self.follow_up(daemon, follow_ups).await;
        let removed = self.remove_dependencies(daemon).await;
        failure.map_or(followed.and(removed), Err)
    }

    /// Write each dependency that a blocker of the space `id` waits for,
    /// and record what the forge said. A dependency the forge failed to
    /// answer for keeps waiting, for the next blocker check. Returns what
    /// follows the record, which stands whatever failed.
    pub(crate) async fn write_dependencies(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> (FollowUps, Result<()>) {
        match self.write_waiting(daemon, id).await {
            Ok((follow_ups, failure)) => (follow_ups, failure.map_or(Ok(()), Err)),
            Err(error) => (FollowUps::default(), Err(error)),
        }
    }

    /// Fails when the record fails; returns the forge's first failure.
    async fn write_waiting(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<(FollowUps, Option<anyhow::Error>)> {
        let waiting = self.waiting_dependencies(id).await?;
        let Some(_claim) = self.claim_issues(&waiting).await? else {
            return Ok((FollowUps::default(), None));
        };
        // A blocker added while the claim waited, for an issue it does not
        // cover, is its own write's to follow up.
        let claimed: BTreeSet<String> = waiting.iter().map(Pair::claim_subject).collect();
        let waiting: BTreeSet<Pair> = (self.waiting_dependencies(id).await?)
            .into_iter()
            .filter(|pair| claimed.contains(&pair.claim_subject()))
            .collect();
        let mut outcomes = HashMap::new();
        let mut failure = None;
        for pair in waiting {
            match self.write_dependency(daemon, &pair).await {
                Ok(outcome) => {
                    outcomes.insert(pair, outcome);
                }
                Err(error) => {
                    let error = error.context(format!("record {} on {}", pair.blocker, pair.issue));
                    failure.get_or_insert(error);
                }
            }
        }
        if outcomes.is_empty() {
            return Ok((FollowUps::default(), failure));
        }
        let (id, now) = (id.clone(), UnixTime::now());
        let follow_ups = (self.store)
            .write(move |tx| record_written(tx, &id, &outcomes, now))
            .await?;
        Ok((follow_ups, failure))
    }

    /// The dependencies blockers of the space `id` wait for.
    async fn waiting_dependencies(&self, id: &SpaceId) -> Result<BTreeSet<Pair>> {
        let plan = stored(&self.store.state(), id);
        Ok((plan.into_iter())
            .flat_map(|(plan, _)| plan.dependencies().collect::<Vec<_>>())
            .filter(|(_, state)| *state == DependencyState::Writing)
            .map(|(pair, _)| pair)
            .collect())
    }

    /// Claim the dependencies of the issues of `pairs`; none for no pairs.
    async fn claim_issues(&self, pairs: &BTreeSet<Pair>) -> Result<Option<Claim>> {
        if pairs.is_empty() {
            return Ok(None);
        }
        let issues: BTreeSet<String> = pairs.iter().map(Pair::claim_subject).collect();
        let wanted = Wanted::exclusive(ClaimKind::IssueDependencies, issues);
        Ok(Some(self.claims.take(wanted).await?))
    }

    /// Write `pair` unless the forge records it already. One Shoal asked
    /// the forge for before a crash counts as Shoal's when the forge has
    /// it. The caller claims the issue's dependencies.
    async fn write_dependency(&self, daemon: &dyn Daemon, pair: &Pair) -> Result<Outcome> {
        let target = (self.issue_forge(&pair.issue, self.forges.agent_account())).await?;
        let blocker: ItemRef = pair.blocker.parse()?;
        let listed = target.dependencies().await?;
        if listed.iter().any(|listed| blocks(listed, &blocker)) {
            let ours = writes::attempted(&self.store.state(), pair);
            return Ok(Ok(match ours {
                true => Recorded::Added,
                false => Recorded::Existing,
            }));
        }
        let attempt = pair.clone();
        (self.store)
            .write(move |tx| {
                writes::attempt(tx, &attempt);
                Ok(())
            })
            .await?;
        let added = (target.forge)
            .add_issue_dependency(&target.account, target.number, &blocker)
            .await?;
        if added == Ok(Recorded::Added) {
            self.record_own(daemon, &target, &blocker, true).await;
        }
        Ok(added)
    }

    /// Record a dependency Shoal just added or removed as every space's own
    /// edit of the issue.
    async fn record_own(
        &self,
        daemon: &dyn Daemon,
        target: &IssueForge,
        blocker: &ItemRef,
        added: bool,
    ) {
        if let Some(edited) = own_edit(target, blocker, added).await {
            (daemon.watches().record_shoal_edit(&target.issue, edited)).await;
        }
    }

    /// Remove each queued dependency that no blocker ties from the forge,
    /// and forget those it removed. One a blocker of another space ties
    /// stays queued until that blocker goes or takes it over; one that
    /// fails stays queued for the next blocker check.
    pub(crate) async fn remove_dependencies(&self, daemon: &dyn Daemon) -> Result<()> {
        self.abandon_orphan_attempts().await?;
        let queued = removals::all(&self.store.state());
        let mut failure = None;
        for pair in queued {
            if let Err(error) = self.remove_dependency(daemon, &pair).await {
                let error = error.context(format!("remove {} from {}", pair.blocker, pair.issue));
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }

    /// Queue the removal of what each write attempt no blocker waits for
    /// may have written, once no write under way can answer for it.
    async fn abandon_orphan_attempts(&self) -> Result<()> {
        for pair in self.store.read(writes::orphans).await? {
            let wanted = Wanted::exclusive(ClaimKind::IssueDependencies, [pair.claim_subject()]);
            let _claim = self.claims.take(wanted).await?;
            (self.store)
                .write(move |tx| writes::abandon_orphan(tx, &pair))
                .await?;
        }
        Ok(())
    }

    /// Remove the dependency `pair` names wherever the forge lists it, and
    /// forget its removal, unless a blocker ties it again; one the forge no
    /// longer lists needs nothing.
    async fn remove_dependency(&self, daemon: &dyn Daemon, pair: &Pair) -> Result<()> {
        let wanted = Wanted::exclusive(ClaimKind::IssueDependencies, [pair.claim_subject()]);
        let _claim = self.claims.take(wanted).await?;
        let starting = pair.clone();
        let start = (self.store)
            .write(move |tx| removals::start(tx, &starting))
            .await?;
        if start != Start::Removing {
            return Ok(());
        }
        let target = (self.issue_forge(&pair.issue, self.forges.agent_account())).await?;
        if worked_elsewhere(daemon, &target.issue).await? {
            // Another machine's blockers may tie it, which no record here
            // shows, so it stays on the forge, as assignees do.
            let left = BTreeSet::from([pair.clone()]);
            return (self.store)
                .write(move |tx| {
                    removals::forget(tx, &left);
                    Ok(())
                })
                .await;
        }
        let blocker: ItemRef = pair.blocker.parse()?;
        let listed = target.dependencies().await?;
        for dependency in listed.iter().filter(|listed| blocks(listed, &blocker)) {
            (target.forge)
                .remove_issue_dependency(&target.account, target.number, dependency)
                .await?;
            (self.record_own(daemon, &target, &dependency.blocker, false)).await;
        }
        let removed = BTreeSet::from([pair.clone()]);
        (self.store)
            .write(move |tx| {
                removals::forget(tx, &removed);
                Ok(())
            })
            .await
    }

    /// The dependencies that blockers of `plans` tie which the forge no
    /// longer records, reading each issue's dependencies once, with the
    /// claim on those issues' dependencies, which the caller holds until it
    /// has cleared their blockers. An issue whose read fails counts as
    /// recording them all, and is logged.
    pub(crate) async fn removed_dependencies<'a>(
        &self,
        plans: impl IntoIterator<Item = &'a Plan>,
    ) -> Result<(BTreeSet<Pair>, Option<Claim>)> {
        let tied: BTreeSet<Pair> = (plans.into_iter())
            .flat_map(|plan| plan.dependencies().collect::<Vec<_>>())
            .filter(|(_, state)| *state != DependencyState::Writing)
            .map(|(pair, _)| pair)
            .collect();
        let claim = self.claim_issues(&tied).await?;
        let mut by_issue: BTreeMap<&str, Vec<&Pair>> = BTreeMap::new();
        for pair in &tied {
            by_issue.entry(&pair.issue).or_default().push(pair);
        }
        let mut removed = BTreeSet::new();
        for (issue, pairs) in by_issue {
            let listed = match self.issue_forge(issue, self.forges.user_account()).await {
                Ok(target) => target.dependencies().await,
                Err(error) => Err(error),
            };
            let listed = match listed {
                Ok(listed) => listed,
                Err(error) => {
                    crate::log!("dependencies of {issue} unread: {error:#}");
                    continue;
                }
            };
            for pair in pairs {
                let recorded = (pair.blocker.parse::<ItemRef>())
                    .is_ok_and(|item| listed.iter().any(|listed| blocks(listed, &item)));
                if !recorded {
                    removed.insert(pair.clone());
                }
            }
        }
        Ok((removed, claim))
    }

    pub(in crate::progress) async fn issue_forge(
        &self,
        issue: &str,
        account: Account,
    ) -> Result<IssueForge> {
        let issue: ItemRef = issue.parse().context("read the issue's URL")?;
        let forge = self.forges.item_forge(&issue).await?;
        let number = issue.issue()?;
        Ok(IssueForge {
            issue,
            number,
            forge,
            account,
        })
    }
}

/// The edit of the issue of `target` that adding or removing `blocker`
/// just made, under the URL the forge lists it by. A failed read, which
/// only lets watches report it, is logged.
pub(in crate::progress) async fn own_edit(
    target: &IssueForge,
    blocker: &ItemRef,
    added: bool,
) -> Option<Edited> {
    let url = match added {
        false => Ok(Some(blocker.url().to_owned())),
        true => (target.dependencies().await).map(|listed| {
            (listed.iter())
                .find(|listed| blocks(listed, blocker))
                .map(|listed| listed.blocker.url().to_owned())
        }),
    };
    match url {
        Ok(url) => url.map(|url| Edited::dependency(&url, added)),
        Err(error) => {
            crate::log!(
                "the dependency of {} on {blocker} unread: {error:#}",
                target.issue
            );
            None
        }
    }
}

/// Whether a space of another machine of the hub works `issue`; never off
/// a hub. A hub that cannot be reached fails, which keeps the removal
/// queued until it can tell.
pub(in crate::progress) async fn worked_elsewhere(
    daemon: &dyn Daemon,
    issue: &ItemRef,
) -> Result<bool> {
    let view = daemon
        .hub()
        .hub_view(Caller::root(), Question::Control)
        .await?;
    Ok(view.is_some_and(|view| works_elsewhere(&view, issue)))
}

/// Whether a space of another machine than this one works `issue`, as
/// `view` of the hub's directory lists the spaces.
pub(super) fn works_elsewhere(view: &HubView, issue: &ItemRef) -> bool {
    let identity = issue.identity();
    (view.directory.spaces.iter())
        .filter(|listed| listed.machine != view.machine)
        .flat_map(|listed| listed.space.worked_issues())
        .any(|worked| worked.identity() == identity)
}

/// Whether the forge's `dependency` records `blocker`. A blocker's stored
/// URL may take another route than the one the forge's listing builds, so
/// they compare by the items they name.
pub(in crate::progress) fn blocks(dependency: &Dependency, blocker: &ItemRef) -> bool {
    dependency.blocker.identity() == blocker.identity()
}

/// Record `outcomes` on the blockers of the space `id` that wait for them,
/// forget Shoal's attempts at them, and queue the removal of each
/// dependency Shoal wrote that none of them waits for any longer. Returns
/// whether the plan changed.
pub(super) fn record_written(
    tx: &Write<'_>,
    id: &SpaceId,
    outcomes: &HashMap<Pair, Outcome>,
    now: UnixTime,
) -> Result<FollowUps> {
    writes::forget(tx, outcomes.keys());
    let before = stored(&tx.state(), id)
        .map(|(plan, _)| plan)
        .unwrap_or_default();
    let (after, orphans) = before.clone().written(outcomes);
    removals::queue(tx, &orphans);
    let (_, follow_ups) = write(tx, id, &before, after, &[], now)?;
    Ok(follow_ups)
}
