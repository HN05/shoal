//! The forge's side of the blockers' dependencies: writing those that
//! blockers wait for, removing those queued, and reading which of those
//! Shoal tied that the forge no longer records. Shoal writes as the agent
//! account, as it adds assignees, and reads as the user.
use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{Context as _, Result};
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_forge::items::dependency::DependencyRequests;
use shoal_forge_types::items::{dependency::Dependency, reference::ItemRef};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::progress::DependencyState;
use shoal_store::Write;

use super::{Outcome, Pair, removals};
use crate::Spaces;
use crate::progress::{Plan, clearing::blocked_plans, rows, stored, write};
use crate::time::UnixTime;

impl Spaces {
    /// Write the dependencies blockers wait for, and remove those queued,
    /// which a failed forge request or a crash left; the blocker check
    /// runs it.
    pub async fn sync_dependencies(&self) -> Result<()> {
        let blocked = self.store.read(blocked_plans).await?;
        let waiting = (blocked.into_iter()).filter(|blocked| {
            (blocked.plan.dependencies()).any(|(_, state)| state == DependencyState::Writing)
        });
        let mut failure = None;
        for blocked in waiting {
            if let Err(error) = self.write_dependencies(&blocked.space).await {
                failure.get_or_insert(error);
            }
        }
        let removed = self.remove_dependencies().await;
        failure.map_or(removed, Err)
    }

    /// Write each dependency that a blocker of the space `id` waits for,
    /// and record what the forge said. A dependency the forge failed to
    /// answer for keeps waiting, for the next blocker check.
    pub(crate) async fn write_dependencies(&self, id: &SpaceId) -> Result<()> {
        let waiting = self.waiting_dependencies(id).await?;
        if waiting.is_empty() {
            return Ok(());
        }
        // A write that raced another would take the other's for one that
        // existed already, and leave what it wrote to no blocker.
        let issues: BTreeSet<&str> = waiting.iter().map(|pair| pair.issue.as_str()).collect();
        let _claim = (self.claims)
            .take(Wanted::exclusive(ClaimKind::IssueDependencies, issues))
            .await?;
        let waiting = self.waiting_dependencies(id).await?;
        let mut outcomes = HashMap::new();
        let mut failure = None;
        for pair in waiting {
            match self.write_dependency(&pair).await {
                Ok(outcome) => {
                    outcomes.insert(pair, outcome);
                }
                Err(error) => {
                    let error = error.context(format!("record {} on {}", pair.blocker, pair.issue));
                    failure.get_or_insert(error);
                }
            }
        }
        if !outcomes.is_empty() {
            let (id, now) = (id.clone(), UnixTime::now());
            let changed = (self.store)
                .write(move |tx| {
                    record_written(tx, &id, &outcomes, now).map(|changed| (id, changed))
                })
                .await?;
            if let (id, true) = changed {
                self.publications.request(&id);
            }
        }
        failure.map_or(Ok(()), Err)
    }

    /// The dependencies blockers of the space `id` wait for.
    async fn waiting_dependencies(&self, id: &SpaceId) -> Result<BTreeSet<Pair>> {
        let query = id.clone();
        let plan = self.store.read(move |db| stored(db, &query)).await?;
        Ok((plan.into_iter())
            .flat_map(|(plan, _)| plan.dependencies().collect::<Vec<_>>())
            .filter(|(_, state)| *state == DependencyState::Writing)
            .map(|(pair, _)| pair)
            .collect())
    }

    async fn write_dependency(&self, pair: &Pair) -> Result<Outcome> {
        let issue: ItemRef = pair.issue.parse()?;
        let blocker: ItemRef = pair.blocker.parse()?;
        let forge = self.forges.item_forge(&issue).await?;
        let account = self.forges.agent_account();
        (forge.add_issue_dependency(&account, issue.issue()?, &blocker)).await
    }

    /// Remove each queued dependency that no blocker ties from the forge,
    /// and forget those it removed. One a blocker of another space ties
    /// stays queued until that blocker goes or takes it over; one that
    /// fails stays queued for the next blocker check.
    pub(crate) async fn remove_dependencies(&self) -> Result<()> {
        let queued = self.store.read(removals::queued).await?;
        let mut failure = None;
        for pair in queued {
            match self.remove_dependency(&pair).await {
                Ok(false) => {}
                Ok(true) => {
                    let removed = BTreeSet::from([pair]);
                    (self.store)
                        .write(move |tx| removals::forget(tx, &removed))
                        .await?;
                }
                Err(error) => {
                    let error =
                        error.context(format!("remove {} from {}", pair.blocker, pair.issue));
                    failure.get_or_insert(error);
                }
            }
        }
        failure.map_or(Ok(()), Err)
    }

    /// Remove the dependency `pair` names, wherever the forge lists it,
    /// unless a blocker ties it; one the forge no longer lists needs
    /// nothing. Returns whether it is gone.
    async fn remove_dependency(&self, pair: &Pair) -> Result<bool> {
        let wanted = Wanted::exclusive(ClaimKind::IssueDependencies, [&pair.issue]);
        let _claim = self.claims.take(wanted).await?;
        if self
            .store
            .read(rows::tied_dependencies)
            .await?
            .contains(pair)
        {
            return Ok(false);
        }
        let issue: ItemRef = pair.issue.parse()?;
        let blocker: ItemRef = pair.blocker.parse()?;
        let forge = self.forges.item_forge(&issue).await?;
        let account = self.forges.agent_account();
        let number = issue.issue()?;
        let listed = forge.issue_dependencies(&account, number).await?;
        for dependency in listed.iter().filter(|listed| blocks(listed, &blocker)) {
            (forge.remove_issue_dependency(&account, number, dependency)).await?;
        }
        Ok(true)
    }

    /// The dependencies that blockers of `plans` tie which the forge no
    /// longer records, reading each issue's dependencies once. An issue
    /// whose read fails counts as recording them all, and is logged.
    pub(crate) async fn removed_dependencies<'a>(
        &self,
        plans: impl IntoIterator<Item = &'a Plan>,
    ) -> BTreeSet<Pair> {
        let mut tied: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for plan in plans {
            let recorded =
                (plan.dependencies()).filter(|(_, state)| *state != DependencyState::Writing);
            for (pair, _) in recorded {
                tied.entry(pair.issue).or_default().insert(pair.blocker);
            }
        }
        let mut removed = BTreeSet::new();
        for (issue, blockers) in tied {
            let listed = match self.issue_dependencies(&issue).await {
                Ok(listed) => listed,
                Err(error) => {
                    crate::log!("dependencies of {issue} unread: {error:#}");
                    continue;
                }
            };
            for blocker in blockers {
                let recorded = (blocker.parse::<ItemRef>())
                    .is_ok_and(|item| listed.iter().any(|listed| blocks(listed, &item)));
                if !recorded {
                    removed.insert(Pair {
                        issue: issue.clone(),
                        blocker,
                    });
                }
            }
        }
        removed
    }

    async fn issue_dependencies(&self, issue: &str) -> Result<Vec<Dependency>> {
        let issue: ItemRef = issue.parse().context("read the issue's URL")?;
        let forge = self.forges.item_forge(&issue).await?;
        let account = self.forges.user_account();
        forge.issue_dependencies(&account, issue.issue()?).await
    }
}

/// Whether the forge's `dependency` records `blocker`. A blocker's stored
/// URL may take another route than the one the forge's listing builds,
/// so they compare by repository and number; forges match repository
/// paths in any letter case, and number issues and PRs alike where a
/// dependency takes both.
pub(super) fn blocks(dependency: &Dependency, blocker: &ItemRef) -> bool {
    let (listed, stored) = (dependency.blocker.repository(), blocker.repository());
    listed.host.eq_ignore_ascii_case(&stored.host)
        && listed.path.eq_ignore_ascii_case(&stored.path)
        && dependency.blocker.number().get() == blocker.number().get()
}

/// Record `outcomes` on the blockers of the space `id` that wait for them,
/// and queue the removal of each dependency Shoal wrote that none of them
/// waits for any longer. Returns whether the plan changed.
fn record_written(
    tx: &Write<'_>,
    id: &SpaceId,
    outcomes: &HashMap<Pair, Outcome>,
    now: UnixTime,
) -> Result<bool> {
    let before = stored(tx, id)?.map(|(plan, _)| plan).unwrap_or_default();
    let (after, orphans) = before.clone().written(outcomes);
    removals::queue(tx, &orphans)?;
    Ok(write(tx, id, &before, after, &[], now)?.is_some())
}
