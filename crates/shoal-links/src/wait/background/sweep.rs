use super::pass::Pass;
use std::sync::Arc;

use anyhow::Result;
use futures_util::{StreamExt, stream};
use shoal_forge::updates::Snapshot;
use shoal_protocol::{hub::polls::Follow, model::Space, state::WorkspaceState, time::UnixTime};

use crate::{
    Links,
    daemon::Daemon,
    space::LinkSpace,
    wait::{
        branch_report::{BranchReport, branch_report},
        followed::{Follower, followed_items, opened_open_prs},
        reads::Lookup,
        sharing,
    },
};

/// How many spaces the background poll reads at once: a slow forge must not
/// hold back every other space's poll.
const POLLED_SPACES_AT_ONCE: usize = 4;

impl Links {
    /// Poll the linked items of every polled space and queue the changes on
    /// each space's cursor. Announce what this machine follows and polls to
    /// the hub's other machines, and read the items it polls for them.
    pub async fn poll_linked_item_activity(self: &Arc<Self>, daemon: &dyn Daemon) -> Result<()> {
        let now = UnixTime::now();
        let hosts = self.announce_polled_hosts(now);
        let listed = self.watch_starts().mark();
        let present = daemon.spaces().present_spaces().await?;
        // A space busy for a while, such as one updating, keeps its guard.
        self.observed.keep_spaces(&present);
        self.watch_starts().keep_spaces(&present, listed);
        let pass = Pass::new(self.poll_start(), self.poll_history.take());
        let spaces = self.polled(daemon, present).await?;
        let result = self.poll_spaces(daemon, spaces, &pass).await;
        self.poll_for_others(&hosts, UnixTime::now(), &pass).await;
        pass.save(&self.poll_history);
        result
    }

    async fn poll_spaces(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        spaces: Vec<LinkSpace>,
        pass: &Pass,
    ) -> Result<()> {
        let mut polls = stream::iter(spaces)
            .map(|space| async move {
                let polled = self.poll_in_pass(daemon, &space, pass).await;
                (space, polled)
            })
            .buffer_unordered(POLLED_SPACES_AT_ONCE);
        let mut failure = None;
        let mut follows = Vec::new();
        while let Some((space, polled)) = polls.next().await {
            follows.extend(polled.follows);
            let Err(error) = polled.outcome else {
                continue;
            };
            // The limit is the forge's, not the space's; a later poll retries.
            if self.notify_rate_limit(&error).await {
                continue;
            }
            failure.get_or_insert_with(|| {
                error.context(format!("background item activity for {}", space.name))
            });
        }
        self.announce_follows(follows);
        failure.map_or(Ok(()), Err)
    }

    pub async fn polled_spaces(&self, daemon: &dyn Daemon) -> Result<Vec<LinkSpace>> {
        self.polled(daemon, daemon.spaces().present_spaces().await?)
            .await
    }

    async fn polled(&self, daemon: &dyn Daemon, present: Vec<Space>) -> Result<Vec<LinkSpace>> {
        let mut spaces = Vec::new();
        for space in present {
            if space.repository_id().is_none() {
                continue;
            }
            if is_ready(&space) {
                spaces.push(LinkSpace::own(space)?);
            } else if space.worktree().is_some_and(|tree| {
                tree.state == WorkspaceState::Preparing && tree.checkout.is_pending()
            }) && !space.links.issues.is_empty()
            {
                match self.own_link_space(daemon, space).await {
                    Ok(linked) => spaces.push(linked),
                    Err(error) => {
                        shoal_daemon_base::log!("cannot poll pending workspace issues: {error:#}")
                    }
                }
            }
        }
        Ok(spaces)
    }

    /// Link the runs of the space's merges, then read the activity of its
    /// polled items, and record and queue what changed. A failed lookup of
    /// either holds back neither.
    pub async fn poll_space_item_activity(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        space: &LinkSpace,
    ) -> SpacePoll {
        self.poll_in_pass(
            daemon,
            space,
            &Pass::new(self.poll_start(), Default::default()),
        )
        .await
    }

    async fn poll_in_pass(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        pass: &Pass,
    ) -> SpacePoll {
        if !is_ready(space) {
            return self.poll_space_items(daemon, space, pass).await;
        }
        let recovered = self.recover_assignments(daemon, &space.id).await;
        let followed = self.follow_merge_runs(daemon, space).await;
        let retained = self.follow_retained_merges(daemon, &space.id).await;
        let mut polled = self.poll_space_items(daemon, space, pass).await;
        polled.outcome = polled.outcome.and(followed).and(retained).and(recovered);
        polled
    }

    /// Read the activity of the space's polled items, and of the opened PRs
    /// whose merges it follows, and record and queue what changed. Takes
    /// the reads other machines of the hub share where it is their turn to
    /// read.
    async fn poll_space_items(
        &self,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        pass: &Pass,
    ) -> SpacePoll {
        let lookups = match self.space_lookups(space) {
            Ok(lookups) => lookups,
            Err(error) => return SpacePoll::failed(error),
        };
        let follows = (lookups.items.iter())
            .map(|lookup| sharing::follow(&lookup.item))
            .collect();
        let outcome = self.poll_lookups(daemon, space, lookups, pass).await;
        SpacePoll { follows, outcome }
    }

    /// The items the background poll looks up for `space`: those it follows
    /// whose activity is still to come, and the open PRs it opened, read
    /// for their merges, conflicts and review statuses.
    fn space_lookups(&self, space: &LinkSpace) -> Result<SpaceLookups> {
        let state = self.store.state();
        if !is_ready(space) {
            let issues = crate::linked::assigned_urls(&state, &space.id)?;
            return Ok(SpaceLookups {
                any: !issues.is_empty(),
                items: self.items_to_look_up(space, issues, Follower::Background),
                report: None,
            });
        }
        let followed = followed_items(&state, &space.id, None)?;
        let opened = opened_open_prs(&state, &space.id)?;
        let any = !followed.is_empty() || !opened.is_empty();
        let report = Some(branch_report(&state, &space.id));
        let mut items = self.items_to_look_up(space, followed, Follower::Background);
        items.extend(opened.into_iter().map(Lookup::from));
        Ok(SpaceLookups { items, report, any })
    }

    /// Read or take the activity of `lookups`, and record and queue what
    /// changed of them and of the space's branch.
    async fn poll_lookups(
        &self,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        lookups: SpaceLookups,
        pass: &Pass,
    ) -> Result<()> {
        if !lookups.any {
            return Ok(());
        }
        let turns = self.take_turns(&space.id, lookups.items, pass);
        let (activity, looked_up) = pass.activity(self, turns.read).await;
        let mut observations = Vec::new();
        observations.extend(
            self.background_branch_observation(daemon, space, lookups.report)
                .await,
        );
        let baseline: Vec<_> = (activity.iter().cloned()).chain(turns.baseline).collect();
        if !baseline.is_empty() {
            let recorded = self.record_polled_baseline(daemon, &space.id, baseline, &turns.began);
            self.follow_up(daemon, recorded.await?).await;
        }
        if !is_ready(space) {
            return looked_up;
        }
        observations.splice(0..0, activity.into_iter().chain(turns.cursor));
        let start = pass.start;
        (self.queue_polled_updates(daemon, &space.id, observations, start, turns.began)).await?;
        looked_up
    }

    /// The background poll's check of `space`'s branch, made only beside an
    /// assigned PR: without one, a watch checks the branch.
    async fn background_branch_observation(
        &self,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        report: Option<BranchReport>,
    ) -> Option<(String, Snapshot)> {
        let report = report?;
        let branch = space
            .branch()
            .filter(|_| report == BranchReport::ChangedOnBothSides)?;
        self.branch_observation(daemon, space, branch.to_owned(), report)
            .await
    }
}

/// What a background poll of one space found: the items it follows, which
/// the machine announces, and whether it polled them.
pub struct SpacePoll {
    pub follows: Vec<Follow>,
    pub outcome: Result<()>,
}

impl SpacePoll {
    fn failed(error: anyhow::Error) -> Self {
        Self {
            follows: Vec::new(),
            outcome: Err(error),
        }
    }
}

/// The items a background poll looks up for a space, and what its check of
/// the space's branch reports.
struct SpaceLookups {
    items: Vec<Lookup>,
    report: Option<BranchReport>,
    /// Whether the space follows any item, so its branch is checked.
    any: bool,
}

/// Whether `space` is ready for work: a worktree once its setup readied it;
/// a space without one has no setup to wait for.
fn is_ready(space: &Space) -> bool {
    (space.worktree()).is_none_or(|worktree| worktree.state == WorkspaceState::Ready)
}
