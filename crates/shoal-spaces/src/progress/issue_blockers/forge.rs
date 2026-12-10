//! The forge's side of an issue's own blockers: adding and removing its
//! dependencies, and finding the lines its body lists, as the account that
//! edits the issue. Each change holds the issue's `IssueDependencies`
//! claim, which a watch's poll reads as Shoal's own change under way, and
//! records the change as the acting space's own.
use anyhow::Result;
use shoal_daemon_base::blockers::IssueBlockerEdit;
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_forge::items::{dependency::DependencyRequests, item::ItemRequests};
use shoal_forge_types::items::{
    dependency::{BlockerChange, IssueBlocker},
    link::ItemKind,
    reference::ItemRef,
};
use shoal_ids::space_ids::SpaceId;

use super::{added, check, record_added, record_removed};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::follow_ups::FollowUps;
use crate::progress::Cleared;
use crate::progress::blocker_sections::deleted;
use crate::progress::dependencies::forge::{IssueForge, blocks, own_edit};
use crate::time::UnixTime;

/// What a change of an issue's blockers did.
pub struct Changed {
    pub blockers: Vec<IssueBlocker>,
    /// The spaces whose blockers a removal lifted.
    pub cleared: Vec<Cleared>,
}

impl Spaces {
    /// Add the blockers `edit` names to its issue, then remove those it
    /// names to remove.
    pub async fn change_issue_blockers(
        &self,
        daemon: &dyn Daemon,
        edit: IssueBlockerEdit,
    ) -> Result<Changed> {
        let IssueBlockerEdit {
            space,
            issue,
            account,
            add,
            remove,
        } = edit;
        check(&issue, add.iter().chain(&remove))?;
        let target = self.issue_forge(issue.url(), account).await?;
        let wanted = Wanted::exclusive(ClaimKind::IssueDependencies, [issue.identity()]);
        let claim = self.claims.take(wanted).await?;
        let space = space.as_ref();
        let mut changed = Changed {
            blockers: Vec::new(),
            cleared: Vec::new(),
        };
        let mut follow_ups = FollowUps::default();
        for blocker in &add {
            let (change, more) = self
                .add_issue_blocker(daemon, &target, space, blocker)
                .await?;
            changed.blockers.push(change);
            follow_ups = follow_ups.and(more);
        }
        for blocker in &remove {
            let removed = self.remove_issue_blocker(daemon, &target, space, blocker);
            let (change, cleared, more) = removed.await?;
            changed.blockers.push(change);
            changed.cleared.extend(cleared);
            follow_ups = follow_ups.and(more);
        }
        // A follow-up may change the issue's dependencies, which claims them.
        drop(claim);
        self.follow_up(daemon, follow_ups).await?;
        Ok(changed)
    }

    /// Record `blocker` as a dependency of the issue of `target`, or else
    /// as a line of its section, and hand it over to the issue.
    async fn add_issue_blocker(
        &self,
        daemon: &dyn Daemon,
        target: &IssueForge,
        space: Option<&SpaceId>,
        blocker: &ItemRef,
    ) -> Result<(IssueBlocker, FollowUps)> {
        let answer = (target.forge)
            .add_issue_dependency(&target.account, target.number, blocker)
            .await?;
        let change = added(answer);
        if change == BlockerChange::Dependency {
            record_edit(daemon, space, target, blocker, true).await;
        }
        let (issue, item, now) = (target.issue.clone(), blocker.clone(), UnixTime::now());
        let recorded = change.clone();
        let follow_ups = (self.store)
            .write(move |tx| record_added(tx, &issue, &item, &recorded, now))
            .await?;
        let blocker = blocker.clone();
        Ok((IssueBlocker { blocker, change }, follow_ups))
    }

    /// Remove each dependency of the issue of `target` on `blocker`,
    /// whoever wrote it, and its line, lifting every space's blocker that
    /// either records.
    async fn remove_issue_blocker(
        &self,
        daemon: &dyn Daemon,
        target: &IssueForge,
        space: Option<&SpaceId>,
        blocker: &ItemRef,
    ) -> Result<(IssueBlocker, Vec<Cleared>, FollowUps)> {
        let listed = target.dependencies().await?;
        let mut dependency = false;
        for found in listed.iter().filter(|listed| blocks(listed, blocker)) {
            (target.forge)
                .remove_issue_dependency(&target.account, target.number, found)
                .await?;
            record_edit(daemon, space, target, &found.blocker, false).await;
            dependency = true;
        }
        let shown = self.section_lists(target, blocker).await?;
        let (issue, item, now) = (target.issue.clone(), blocker.clone(), UnixTime::now());
        let removed = (self.store)
            .write(move |tx| record_removed(tx, &issue, &item, shown, now))
            .await?;
        let change = BlockerChange::Removed {
            dependency,
            line: removed.line,
        };
        let blocker = blocker.clone();
        let change = IssueBlocker { blocker, change };
        Ok((change, removed.cleared, removed.follow_ups))
    }

    /// Whether the "Blocked by" section of the issue of `target` has a line
    /// of `blocker`, whoever wrote it.
    async fn section_lists(&self, target: &IssueForge, blocker: &ItemRef) -> Result<bool> {
        let number = target.number.get();
        let current = (target.forge)
            .read(&target.account, ItemKind::Issue, number)
            .await?;
        Ok(deleted(&current.body, [blocker.url()]).is_empty())
    }
}

/// Record the change of the dependency of the issue of `target` on
/// `blocker` as the acting `space`'s own edit; the user's own needs none.
/// A failure only lets the space's watch report it.
async fn record_edit(
    daemon: &dyn Daemon,
    space: Option<&SpaceId>,
    target: &IssueForge,
    blocker: &ItemRef,
    added: bool,
) {
    let Some(id) = space else {
        return;
    };
    let Some(edited) = own_edit(target, blocker, added).await else {
        return;
    };
    let recorded = daemon
        .watches()
        .record_space_edit(id, &target.issue, edited);
    if let Err(error) = recorded.await {
        crate::log!("{id}'s change of {} unrecorded: {error:#}", target.issue);
    }
}
