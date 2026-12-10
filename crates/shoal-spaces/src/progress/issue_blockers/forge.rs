//! The forge's side of an issue's own blockers: adding and removing its
//! dependencies and the lines of its "Blocked by" section, as the account
//! that edits the issue. Each change holds the issue's `IssueDependencies`
//! claim, which a watch's poll reads as Shoal's own change under way, and
//! records the change as the acting space's own.
use anyhow::{Context as _, Error, Result};
use shoal_daemon_base::blockers::IssueBlockerEdit;
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_forge::items::dependency::DependencyRequests;
use shoal_forge::updates::Edited;
use shoal_forge_types::items::{
    dependency::{BlockerChange, IssueBlocker},
    reference::ItemRef,
};
use shoal_ids::space_ids::SpaceId;

use super::{added, check, record_added, record_removed};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::follow_ups::FollowUps;
use crate::progress::Cleared;
use crate::progress::dependencies::forge::{IssueForge, blocks, own_edit};
use crate::time::UnixTime;

/// What a change of an issue's blockers did.
pub struct Changed {
    /// What each blocker it reached became.
    pub blockers: Vec<IssueBlocker>,
    /// The spaces whose blockers a removal lifted.
    pub cleared: Vec<Cleared>,
    /// Why it stopped before the rest; what it did before stays done.
    pub failure: Option<Error>,
}

/// What a change of one blocker did.
struct Done {
    blocker: IssueBlocker,
    cleared: Vec<Cleared>,
    follow_ups: FollowUps,
}

/// One blocker to add or to remove.
enum Step<'a> {
    Add(&'a ItemRef),
    Remove(&'a ItemRef),
}

impl Spaces {
    /// Add the blockers `edit` names to its issue, then remove those it
    /// names to remove. A failure stops the rest, and the changes made
    /// before it still take their follow-ups.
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
        let steps = (add.iter().map(Step::Add)).chain(remove.iter().map(Step::Remove));
        let mut changed = Changed {
            blockers: Vec::new(),
            cleared: Vec::new(),
            failure: None,
        };
        let mut follow_ups = FollowUps::default();
        for step in steps {
            match self
                .change_issue_blocker(daemon, &target, space.as_ref(), step)
                .await
            {
                Ok(done) => {
                    changed.blockers.push(done.blocker);
                    changed.cleared.extend(done.cleared);
                    follow_ups = follow_ups.and(done.follow_ups);
                }
                Err(error) => {
                    changed.failure = Some(error);
                    break;
                }
            }
        }
        // A follow-up may change the issue's dependencies, which claims them.
        drop(claim);
        self.follow_up(daemon, follow_ups).await?;
        Ok(changed)
    }

    async fn change_issue_blocker(
        &self,
        daemon: &dyn Daemon,
        target: &IssueForge,
        space: Option<&SpaceId>,
        step: Step<'_>,
    ) -> Result<Done> {
        match step {
            Step::Add(blocker) => (self.add_issue_blocker(daemon, target, space, blocker))
                .await
                .with_context(|| format!("add {blocker} as a blocker")),
            Step::Remove(blocker) => (self.remove_issue_blocker(daemon, target, space, blocker))
                .await
                .with_context(|| format!("remove {blocker} as a blocker")),
        }
    }

    /// Record `blocker` as a dependency of the issue of `target`, or else
    /// as a line of its section, and hand it over to the issue.
    async fn add_issue_blocker(
        &self,
        daemon: &dyn Daemon,
        target: &IssueForge,
        space: Option<&SpaceId>,
        blocker: &ItemRef,
    ) -> Result<Done> {
        let answer = (target.forge)
            .add_issue_dependency(&target.account, target.number, blocker)
            .await?;
        let change = added(answer);
        if change == BlockerChange::Dependency {
            let edited = own_edit(target, blocker, true).await;
            record_edit(daemon, space, target, edited).await;
        }
        let (issue, item, now) = (target.issue.clone(), blocker.clone(), UnixTime::now());
        let recorded = change.clone();
        let follow_ups = (self.store)
            .write(move |tx| record_added(tx, &issue, &item, &recorded, now))
            .await?;
        Ok(Done {
            blocker: IssueBlocker {
                blocker: blocker.clone(),
                change,
            },
            cleared: Vec::new(),
            follow_ups,
        })
    }

    /// Remove each dependency of the issue of `target` on `blocker`, and
    /// each line of its section that names it, whoever wrote them, lifting
    /// every space's blocker that either records.
    async fn remove_issue_blocker(
        &self,
        daemon: &dyn Daemon,
        target: &IssueForge,
        space: Option<&SpaceId>,
        blocker: &ItemRef,
    ) -> Result<Done> {
        let dependency = self.remove_dependencies_on(daemon, target, space, blocker);
        let dependency = dependency.await?;
        // The claims keep the section's writer, and the check for deleted
        // lines, off the body until the removal is recorded.
        let claims = self.claim_section_edit(&target.issue).await?;
        let edited = self.remove_line(target, blocker).await?;
        let shown = edited.is_some();
        record_edit(daemon, space, target, edited).await;
        let (issue, item, now) = (target.issue.clone(), blocker.clone(), UnixTime::now());
        let removed = (self.store)
            .write(move |tx| record_removed(tx, &issue, &item, shown, now))
            .await?;
        drop(claims);
        let change = BlockerChange::Removed {
            dependency,
            line: removed.line,
        };
        Ok(Done {
            blocker: IssueBlocker {
                blocker: blocker.clone(),
                change,
            },
            cleared: removed.cleared,
            follow_ups: removed.follow_ups,
        })
    }

    /// Remove each dependency of the issue of `target` on `blocker`.
    /// Returns whether there was any.
    async fn remove_dependencies_on(
        &self,
        daemon: &dyn Daemon,
        target: &IssueForge,
        space: Option<&SpaceId>,
        blocker: &ItemRef,
    ) -> Result<bool> {
        let listed = target.dependencies().await?;
        let mut removed = false;
        for found in listed.iter().filter(|listed| blocks(listed, blocker)) {
            (target.forge)
                .remove_issue_dependency(&target.account, target.number, found)
                .await?;
            let edited = own_edit(target, &found.blocker, false).await;
            record_edit(daemon, space, target, edited).await;
            removed = true;
        }
        Ok(removed)
    }
}

/// Record `edited`, a change of the issue of `target`, as the acting
/// `space`'s own edit; the user's own needs none. A failure only lets the
/// space's watch report it.
async fn record_edit(
    daemon: &dyn Daemon,
    space: Option<&SpaceId>,
    target: &IssueForge,
    edited: Option<Edited>,
) {
    let (Some(id), Some(edited)) = (space, edited) else {
        return;
    };
    let recorded = daemon
        .watches()
        .record_space_edit(id, &target.issue, edited);
    if let Err(error) = recorded.await {
        crate::log!("{id}'s change of {} unrecorded: {error:#}", target.issue);
    }
}
