//! What blocks a queued launch, and when each blocker clears.
//! `docs/design/queue.md` gives the rules.
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::progress::Blocker;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::{State, Write};
use std::collections::{HashMap, HashSet};

use anyhow::{Result, bail};
pub use shoal_daemon_base::blockers::{Lookup, Lookups, Readiness, Target};
use shoal_store::agent_queue::{EntryState, StoredQueueEntry};

use super::pooled::ClaimStep;
use super::pooled::PooledOffer;
use super::state::PooledWaits;
use crate::Agents;
use crate::daemon::{Daemon, Records};
use crate::follow_ups::FollowUps;
use crate::model::Workspace;
use crate::state::BlockerKind;
use crate::state::QueueKind;

mod admission;
pub mod assignments;
pub mod dependents;
pub mod editing;
pub(crate) mod elsewhere;
mod labels;
pub(crate) mod records;

pub(super) use admission::space_blocked;
use elsewhere::Directory;
pub use elsewhere::SpacesElsewhere;

/// What Shoal tells an agent it stops because its space is blocked, which
/// waits for the agent's restore and so starts its turn there. The restore
/// may come while the space is still blocked, for an alert, which other
/// alerts then say.
pub const STOPPED_BLOCKED: &str =
    "Shoal stopped you once a turn ended while your work was blocked, and has restored you.";

/// One blocker as admission sees it.
#[derive(Debug, Clone)]
enum Progress {
    Complete,
    /// The workspace of this name is done at its current HEAD.
    Done(String),
    Waiting(String),
    Removed(String),
}

impl Progress {
    fn for_dependent(self, dependent: &SpaceSelector) -> Self {
        match self {
            Self::Removed(id) => {
                Self::Waiting(shoal_protocol::progress::removed_blocker(dependent, &id))
            }
            other => other,
        }
    }
}

/// A recorded blocker of a waiting launch or a space in `repository`, or in
/// none, whose issue blockers any repository's workspaces may clear.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Recorded {
    repository: Option<RepositoryId>,
    kind: BlockerKind,
    target: String,
}

/// Record `blockers` as what blocks `entry`, a launch in `repository`, or
/// in none, finding the spaces of other machines they name in
/// `elsewhere`.
pub fn record(
    db: &Write<'_>,
    records: &dyn Records,
    (entry, repository): (&QueueEntryId, Option<&RepositoryId>),
    blockers: &[Blocker],
    elsewhere: &SpacesElsewhere,
) -> Result<()> {
    for blocker in blockers {
        let (kind, target) = match blocker {
            Blocker::Issue(url) => (BlockerKind::Issue, url.to_string()),
            Blocker::Pr(url) => (BlockerKind::Pr, url.to_string()),
            Blocker::CiRun(url) => (BlockerKind::CiRun, url.to_string()),
            Blocker::Space(selector) => {
                let found = space(&db.state(), records, Some(entry), repository, selector);
                found.or_else(|error| space_elsewhere(elsewhere, selector).ok_or(error))?
            }
        };
        records::add(db, entry, kind, &target);
    }
    Ok(())
}

// Carried space IDs already identify their targets, even before this
// machine can reach the hub to check them.
pub(super) fn restore(
    db: &Write<'_>,
    entry: &QueueEntryId,
    blockers: &[crate::model::LaunchBlocker],
) {
    for blocker in blockers {
        let (kind, target) = carried_target(blocker);
        records::add(db, entry, kind, &target);
    }
}

fn carried_target(blocker: &crate::model::LaunchBlocker) -> Target {
    use crate::forge::items::link::LinkKind;
    use crate::model::LaunchBlocker;
    match blocker {
        LaunchBlocker::Space { space } => (BlockerKind::Space, space.to_string()),
        LaunchBlocker::Item(item) => {
            let kind = match item.kind() {
                LinkKind::Issue => BlockerKind::Issue,
                LinkKind::Pr => BlockerKind::Pr,
                LinkKind::Ci => BlockerKind::CiRun,
            };
            (kind, item.to_string())
        }
    }
}

/// The space selectors of `blockers` that name no workspace or queued
/// launch here that a launch in `repository`, or in none, could wait for,
/// each with why.
fn unheld_spaces(
    state: &State,
    records: &dyn Records,
    repository: Option<&RepositoryId>,
    blockers: &[Blocker],
) -> Vec<(String, anyhow::Error)> {
    (blockers.iter())
        .filter_map(|blocker| match blocker {
            Blocker::Space(selector) => Some(selector),
            _ => None,
        })
        .filter_map(|selector| {
            let refused = space(state, records, None, repository, selector).err()?;
            Some((selector.clone(), refused))
        })
        .collect()
}

/// The blocker on the space of another machine that `selector` names, as
/// `elsewhere` found it.
fn space_elsewhere(elsewhere: &SpacesElsewhere, selector: &str) -> Option<(BlockerKind, String)> {
    let id = elsewhere.get(selector)?;
    Some((BlockerKind::Space, id.to_string()))
}

/// The space or queued launch of `repository`, other than `entry`, that
/// `selector` names, as [`selected`] finds it, refusing a space a move
/// takes.
fn space(
    state: &State,
    records: &dyn Records,
    entry: Option<&QueueEntryId>,
    repository: Option<&RepositoryId>,
    selector: &str,
) -> Result<(BlockerKind, String)> {
    let (kind, target) = selected(state, records, entry, repository, selector)?;
    if kind == BlockerKind::Space {
        let moving = records.spaces().moving_spaces(state);
        crate::moving::ensure_waitable(state, &moving, &SpaceId::from(target.clone()))?;
    }
    Ok((kind, target))
}

/// The space or queued launch of `repository`, other than `entry`, that
/// `selector` names, of any repository for a launch in none, as a space's
/// own blockers are. A launch that already opened its workspace stands for
/// that workspace.
fn selected(
    state: &State,
    records: &dyn Records,
    entry: Option<&QueueEntryId>,
    repository: Option<&RepositoryId>,
    selector: &str,
) -> Result<(BlockerKind, String)> {
    let selected = match SpaceSelector::parse(selector) {
        Ok(selector) => records.spaces().selected_space(state, &selector)?,
        Err(_) => None,
    };
    if let Some(id) = selected
        && space_of(state, &id, repository)
    {
        return Ok((BlockerKind::Space, id.into()));
    }
    let selected_id = QueueEntryId::from(selector.to_owned());
    let launch = shoal_store::agent_queue::get(state, &selected_id).filter(|launch| {
        launch.kind() == QueueKind::Launch
            && entry != Some(&launch.id)
            && repository.is_none_or(|repository| launch.repository_id.as_ref() == Some(repository))
    });
    match launch {
        Some(launch) => Ok(match &launch.space_id {
            Some(workspace) => (BlockerKind::Space, workspace.to_string()),
            None => (BlockerKind::Launch, launch.id.to_string()),
        }),
        None if repository.is_some() => {
            bail!("{selector} is neither a space nor a queued agent of this repository")
        }
        None => bail!("{selector} is neither a space nor a queued agent"),
    }
}

/// Whether the space `id` belongs to `repository`, or exists for none.
fn space_of(state: &State, id: &SpaceId, repository: Option<&RepositoryId>) -> bool {
    shoal_store::spaces::facts(state, id)
        .is_some_and(|space| repository.is_none_or(|own| space.repository.as_ref() == Some(own)))
}

/// Hold back `entry` until a preparation of `workspace`, the one it opens,
/// whose setup failed, gets past its post-setup hook.
pub fn wait_for_setup(db: &Write<'_>, entry: &QueueEntryId, workspace: &SpaceId) {
    records::add(db, entry, BlockerKind::Setup, workspace.as_str());
}

/// Let the launches that wait for the setup of `workspace` go.
fn release_setup_blockers(db: &Write<'_>, workspace: &SpaceId) -> FollowUps {
    records::forget(db, BlockerKind::Setup, workspace.as_str());
    FollowUps::wake_queue()
}

/// Let `workspace`, which launch `entry` opened, stand for the launch.
pub fn replace_launch(db: &Write<'_>, entry: &QueueEntryId, workspace: &SpaceId) {
    let from = (BlockerKind::Launch, entry.as_str());
    records::replace(db, from, (BlockerKind::Space, workspace.as_str()));
}

impl Agents {
    /// Refuse `blockers` when they name work that a queued launch in
    /// `repository`, or in none, could not wait for.
    pub async fn check_blockers(
        &self,
        daemon: &dyn Daemon,
        repository: Option<&RepositoryId>,
        blockers: Vec<Blocker>,
    ) -> Result<()> {
        self.spaces_elsewhere(daemon, repository, &blockers)
            .await
            .map(drop)
    }

    /// The spaces `blockers` name that this machine does not hold, as the
    /// hub's directory lists them on other machines or in its pool. A
    /// launch here waits for any space of the hub, since the directory
    /// says how each stands. Refused where it lists one nowhere either, as
    /// that blocker names no work a launch in `repository` could wait for.
    pub async fn spaces_elsewhere(
        &self,
        daemon: &dyn Daemon,
        repository: Option<&RepositoryId>,
        blockers: &[Blocker],
    ) -> Result<SpacesElsewhere> {
        let mut elsewhere = SpacesElsewhere::default();
        for (named, listed, refused) in self.unheld_listings(daemon, repository, blockers).await? {
            let Some(id) = listed else {
                return Err(refused);
            };
            elsewhere.insert(named, id);
        }
        Ok(elsewhere)
    }

    /// The `blockers` the pooled start of `pooled`, which this machine
    /// claimed, still waits for, as admission judged them for its bid.
    pub async fn claimed_blockers(
        &self,
        daemon: &dyn Daemon,
        repository: Option<&RepositoryId>,
        (pooled, revision): (&SpaceId, u64),
        blockers: Vec<Blocker>,
    ) -> Result<Vec<Blocker>> {
        let (directory, entry) = (Directory::new(daemon), super::pooled::entry_id(pooled));
        let mut left = Vec::new();
        for blocker in blockers {
            let claimed = (repository, &entry, revision);
            let progress = (self.pooled_progress(daemon, &directory, claimed, &blocker)).await?;
            if let Progress::Waiting(_) | Progress::Removed(_) = progress {
                left.push(blocker);
            }
        }
        Ok(left)
    }

    /// Each space `blockers` name that this machine does not hold, with the
    /// ID the hub's directory lists it by, none where it lists it nowhere,
    /// and why a launch here could not wait for it there.
    async fn unheld_listings(
        &self,
        daemon: &dyn Daemon,
        repository: Option<&RepositoryId>,
        blockers: &[Blocker],
    ) -> Result<Vec<(String, Option<SpaceId>, anyhow::Error)>> {
        let unheld = unheld_spaces(&self.store.state(), &*self.records, repository, blockers);
        let directory = Directory::new(daemon);
        let mut listings = Vec::new();
        for (named, refused) in unheld {
            let id = match SpaceSelector::parse(&named) {
                Ok(selector) => directory.find(&selector).await?.id().cloned(),
                Err(_) => None,
            };
            listings.push((named, id, refused));
        }
        Ok(listings)
    }

    /// The readiness of each waiting launch with blockers, by entry ID.
    pub async fn blocker_readiness(
        &self,
        daemon: &dyn Daemon,
    ) -> Result<HashMap<QueueEntryId, Readiness>> {
        let state = self.store.state();
        let directory = Directory::new(daemon);
        let mut readiness = HashMap::new();
        for (entry, progress) in self.entry_progress(daemon, &state, &directory).await? {
            let groups = super::store::record::get(&state, &entry)
                .and_then(|queued| queued.launch())
                .map_or(&[][..], |launch| launch.assignment_blockers.as_slice());
            readiness.insert(entry, launch_readiness(groups, progress));
        }
        self.hold_launches(&directory, &state, &mut readiness).await;
        Ok(readiness)
    }

    /// The readiness of the launch waiting to open `workspace` by its
    /// blockers besides the workspace's setup, which the setup's own
    /// preparation waits for; `None` when no launch waits there.
    pub async fn opening_readiness(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceId,
    ) -> Result<Option<Readiness>> {
        let workspace = workspace.to_owned();
        let state = self.store.state();
        let recorded = opening_blockers(&state, &workspace);
        let dependent = shoal_store::spaces::shown(&state, &workspace);
        let Some(recorded) = recorded else {
            return Ok(None);
        };
        let directory = Directory::new(daemon);
        let mut progress = Vec::new();
        for blocker in &recorded {
            progress.push(
                self.progress(daemon, &directory, blocker)
                    .await?
                    .for_dependent(&dependent),
            );
        }
        Ok(Some(readiness_of(progress)))
    }

    /// Let the launches waiting for the setup of `workspace` go, once a
    /// preparation there got past its post-setup hook, those whose start
    /// asked for it at once.
    pub async fn release_setup_waits(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceId,
    ) -> Result<()> {
        let released = workspace.to_owned();
        let follow_ups = (self.store)
            .write(move |db| Ok(release_setup_blockers(db, &released)))
            .await?;
        self.start_released_at_once(daemon, workspace).await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    /// The progress of each entry's blockers, looking each one up once.
    async fn entry_progress(
        &self,
        daemon: &dyn Daemon,
        state: &State,
        directory: &Directory<'_>,
    ) -> Result<HashMap<QueueEntryId, Vec<CheckedBlocker>>> {
        let recorded = waiting_blockers(state);
        let mut known = HashMap::new();
        let mut entries: HashMap<QueueEntryId, Vec<CheckedBlocker>> = HashMap::new();
        for (entry, blocker) in recorded {
            let target = blocker.target.clone();
            let progress = match known.get(&blocker) {
                Some(progress) => progress,
                None => {
                    let mut found = self.progress(daemon, directory, &blocker).await?;
                    if blocker.kind != BlockerKind::Setup
                        && let Progress::Waiting(label) = &mut found
                        && label != &target
                    {
                        label.push_str(&format!(" ({target})"));
                    }
                    known.entry(blocker).or_insert(found)
                }
            };
            let dependent =
                shoal_store::agent_queue::get(state, &entry).and_then(|row| row.space_id.as_ref());
            let progress = match dependent {
                Some(id) => progress
                    .clone()
                    .for_dependent(&shoal_store::spaces::shown(state, id)),
                None => progress.clone(),
            };
            entries
                .entry(entry)
                .or_default()
                .push(CheckedBlocker { target, progress });
        }
        Ok(entries)
    }

    async fn progress(
        &self,
        daemon: &dyn Daemon,
        directory: &Directory<'_>,
        blocker: &Recorded,
    ) -> Result<Progress> {
        let Recorded {
            repository,
            kind,
            target,
        } = blocker.clone();
        match kind {
            BlockerKind::Launch => {
                let name = launch_name(&self.store.state(), &target);
                Ok(name.map_or(Progress::Removed(target), Progress::Waiting))
            }
            BlockerKind::Space => {
                let id = SpaceId::from(target);
                match self.held_space_progress(daemon, &id).await? {
                    Some(progress) => Ok(progress),
                    None => Ok(self.space_progress_elsewhere(daemon, directory, &id).await),
                }
            }
            // The row goes once the setup is done. Its workspace is the one
            // the launch opens, which the label calls `its`.
            BlockerKind::Setup => {
                let workspace = SpaceId::from(target);
                let exists =
                    shoal_store::spaces::find_workspace(&self.store.state(), &workspace)?.is_some();
                let seed_build = daemon.repositories().waits_for_seed_build(&workspace);
                Ok(match (exists, seed_build) {
                    (true, true) => {
                        Progress::Waiting("its setup, which waits for a seed build".to_owned())
                    }
                    (true, false) => Progress::Waiting("its setup".to_owned()),
                    (false, _) => Progress::Complete,
                })
            }
            BlockerKind::Issue => {
                let (url, records) = (target.clone(), self.records.clone());
                let linked = (self.store)
                    .read(move |db| {
                        records
                            .links()
                            .issue_workspaces(db, repository.as_ref(), &url)
                    })
                    .await?;
                self.issue_progress(daemon, target, linked).await
            }
            // Only the forge says when these clear; its poll forgets them then.
            BlockerKind::Pr | BlockerKind::CiRun => Ok(Progress::Waiting(target)),
        }
    }

    /// An open issue is done once any workspace that links it is done; until
    /// then it waits under those workspaces' names, or its URL without one.
    async fn issue_progress(
        &self,
        daemon: &dyn Daemon,
        url: String,
        linked: Vec<Workspace>,
    ) -> Result<Progress> {
        let mut waiting = Vec::new();
        for workspace in linked {
            match self.workspace_progress(daemon, workspace).await? {
                Progress::Waiting(name) => waiting.push(name),
                done => return Ok(done),
            }
        }
        Ok(Progress::Waiting(if waiting.is_empty() {
            url
        } else {
            waiting.join(" or ")
        }))
    }

    /// How the space `id` stands as a blocker, where this machine holds
    /// it: a workspace done at its current HEAD, and a chat once it
    /// records completion. None for a space this machine does not hold.
    async fn held_space_progress(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<Progress>> {
        let workspace = shoal_store::spaces::find_workspace(&self.store.state(), id)?;
        if let Some(workspace) = workspace {
            return Ok(Some(self.workspace_progress(daemon, workspace).await?));
        }
        Ok(daemon
            .spaces()
            .find_space(id)
            .await?
            .map(|chat| match chat.completion {
                Some(_) => Progress::Complete,
                None => Progress::Waiting(chat.name.into()),
            }))
    }

    /// Whether the space `id`, which a launch of another machine waits for,
    /// is done here, as [`Self::held_space_progress`] judges it.
    pub async fn done_here(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        let progress = self.held_space_progress(daemon, id).await?;
        Ok(matches!(
            progress,
            Some(Progress::Done(_) | Progress::Complete)
        ))
    }

    /// A space this machine does not hold stands as the hub's `directory`
    /// lists it, but is done only once its machine says it is done at its
    /// current HEAD, which the directory does not show.
    async fn space_progress_elsewhere(
        &self,
        daemon: &dyn Daemon,
        directory: &Directory<'_>,
        id: &SpaceId,
    ) -> Progress {
        let found = directory
            .blocker(self.records.spaces(), &self.store.state(), id)
            .await;
        let listed = (found.as_ref().ok()).and_then(|found| found.listed().cloned());
        match (elsewhere::progress(id, found), listed) {
            (Progress::Done(name), Some(listed)) => {
                match daemon.elsewhere().done_elsewhere(&listed).await {
                    Ok(true) => Progress::Done(name),
                    _ => Progress::Waiting(name),
                }
            }
            (progress, _) => progress,
        }
    }

    /// What cleared the space or issue blocker `target` of a space in
    /// `repository`, as admission decides for a launch: a space done at its
    /// current HEAD, or an issue done in a workspace that links
    /// it; none while it blocks, or for the other kinds, which only the
    /// forge clears.
    pub async fn cleared_locally(
        &self,
        daemon: &dyn Daemon,
        repository: Option<&RepositoryId>,
        kind: BlockerKind,
        target: &str,
    ) -> Result<Option<String>> {
        if !matches!(
            kind,
            BlockerKind::Space | BlockerKind::Issue | BlockerKind::Launch
        ) {
            return Ok(None);
        }
        let recorded = Recorded {
            repository: repository.cloned(),
            kind,
            target: target.to_owned(),
        };
        let directory = Directory::new(daemon);
        Ok(match self.progress(daemon, &directory, &recorded).await? {
            Progress::Complete => Some("it is done".into()),
            Progress::Done(name) => Some(format!("{name} is done")),
            Progress::Waiting(_) | Progress::Removed(_) => None,
        })
    }

    /// A workspace is done while its completion holds at its current HEAD.
    async fn workspace_progress(
        &self,
        daemon: &dyn Daemon,
        workspace: Workspace,
    ) -> Result<Progress> {
        let Some(completion) = daemon.completions().completion(&workspace.id).await? else {
            return Ok(Progress::Waiting(workspace.name.into()));
        };
        match daemon.links().current_head(&workspace).await {
            Ok(head) if head == completion.head => Ok(Progress::Done(workspace.name.into())),
            _ => Ok(Progress::Waiting(workspace.name.into())),
        }
    }

    /// The issues, PRs and CI runs queued launches wait for.
    pub async fn queued_forge_blockers(&self) -> Result<HashSet<Target>> {
        Ok(forge_blockers(&self.store.state()))
    }

    /// The issues, PRs and CI runs the pooled starts the hub offers this
    /// machine wait for, with the starts it bid for and has not recorded.
    pub async fn pooled_forge_blockers(&self, daemon: &dyn Daemon) -> Result<PooledWaits> {
        let offers = daemon.pool().pooled_offers().await?;
        let offered = (offers.iter())
            .flat_map(|offer| {
                let entry = offer.entry_id();
                (offer.blockers.iter())
                    .filter_map(forge_target)
                    .map(move |target| (entry.clone(), offer.blocker_revision, target))
            })
            .collect();
        let claims = self.records.pool().pool_claims(&self.store.state());
        let claiming = (claims.iter())
            .filter(|claim| claim.step != ClaimStep::Recorded)
            .map(|claim| super::pooled::entry_id(&claim.space))
            .collect();
        Ok(PooledWaits { offered, claiming })
    }

    /// Keep what `lookups` found cleared of the pooled starts' blockers
    /// `waits`, which admission reads before this machine bids for them,
    /// and their claim once it won them.
    pub fn keep_pooled_forge_cleared(&self, waits: &PooledWaits, lookups: &Lookups) {
        self.agent_queue.keep_forge_cleared(waits, lookups);
    }

    /// The readiness of each of `offers` that waits for something, by its
    /// entry ID, as this machine judges its own launches' blockers.
    pub(super) async fn pooled_readiness(
        &self,
        daemon: &dyn Daemon,
        offers: &[&PooledOffer],
    ) -> Result<HashMap<QueueEntryId, Readiness>> {
        let directory = Directory::new(daemon);
        let mut readiness = HashMap::new();
        for offer in offers.iter().filter(|offer| !offer.blockers.is_empty()) {
            let (entry, mut progress) = (offer.entry_id(), Vec::new());
            for blocker in &offer.blockers {
                let pooled = (offer.repository.as_ref(), &entry, offer.blocker_revision);
                progress.push(
                    (self.pooled_progress(daemon, &directory, pooled, blocker))
                        .await?
                        .for_dependent(&SpaceSelector::Number(offer.number)),
                );
            }
            readiness.insert(entry, readiness_of(progress));
        }
        Ok(readiness)
    }

    /// The progress of `blocker` of the pooled start `entry` in
    /// `repository`: complete where a lookup here found its forge item
    /// cleared for that start, else as a launch here would judge it.
    async fn pooled_progress(
        &self,
        daemon: &dyn Daemon,
        directory: &Directory<'_>,
        (repository, entry, revision): (Option<&RepositoryId>, &QueueEntryId, u64),
        blocker: &Blocker,
    ) -> Result<Progress> {
        let recorded = (self.pooled_blocker(directory, repository, blocker)).await?;
        let cleared = (
            entry.clone(),
            revision,
            (recorded.kind, recorded.target.clone()),
        );
        match self.agent_queue.forge_cleared(&cleared) {
            true => Ok(Progress::Complete),
            false => self.progress(daemon, directory, &recorded).await,
        }
    }

    /// `blocker` of a pooled start in `repository` as a launch here records
    /// it, with a space by its ID, here or as the directory lists it. A
    /// space found nowhere keeps its selector, which then names no space
    /// left.
    async fn pooled_blocker(
        &self,
        directory: &Directory<'_>,
        repository: Option<&RepositoryId>,
        blocker: &Blocker,
    ) -> Result<Recorded> {
        let (kind, target) = match forge_target(blocker) {
            Some(target) => target,
            None => (
                BlockerKind::Space,
                self.space_target(directory, blocker).await?,
            ),
        };
        Ok(Recorded {
            repository: repository.cloned(),
            kind,
            target,
        })
    }

    async fn space_target(&self, directory: &Directory<'_>, blocker: &Blocker) -> Result<String> {
        let Blocker::Space(named) = blocker else {
            bail!("{blocker:?} names no space");
        };
        let Ok(selector) = SpaceSelector::parse(named) else {
            return Ok(named.clone());
        };
        let here = (self.records.spaces()).selected_space(&self.store.state(), &selector)?;
        if let Some(id) = here {
            return Ok(id.to_string());
        }
        let found = directory.find(&selector).await;
        let id = (found.as_ref().ok()).and_then(|found| found.id());
        Ok(id.map_or_else(|| named.clone(), SpaceId::to_string))
    }

    /// Forget the queued launches' blockers that `lookups` says cleared.
    pub async fn forget_cleared_launch_blockers(&self, lookups: &Lookups) -> Result<()> {
        let cleared: Vec<Target> = (lookups.iter())
            .filter(|(_, lookup)| matches!(lookup, Lookup::Cleared(_)))
            .map(|(target, _)| target.clone())
            .collect();
        self.store
            .write(move |db| {
                forget_blockers(db, &cleared);
                Ok(())
            })
            .await
    }
}

/// The forge item `blocker` waits for, by its kind and URL; none for a
/// space.
fn forge_target(blocker: &Blocker) -> Option<Target> {
    Some(match blocker {
        Blocker::Issue(issue) => (BlockerKind::Issue, issue.to_string()),
        Blocker::Pr(url) => (BlockerKind::Pr, url.to_string()),
        Blocker::CiRun(url) => (BlockerKind::CiRun, url.to_string()),
        Blocker::Space(_) => return None,
    })
}

/// Each blocker of the waiting launches with its entry, in queue order.
fn waiting_blockers(state: &State) -> Vec<(QueueEntryId, Recorded)> {
    let mut recorded = Vec::new();
    for entry in waiting_entries(state) {
        for blocker in records::of_entry(state, &entry.id) {
            let blocker = Recorded {
                repository: entry.repository_id.clone(),
                kind: blocker.kind,
                target: blocker.target.clone(),
            };
            recorded.push((entry.id.clone(), blocker));
        }
    }
    recorded
}

/// The entries that wait in the queue, in queue order.
fn waiting_entries(state: &State) -> impl Iterator<Item = &StoredQueueEntry> {
    (shoal_store::agent_queue::all(state).into_iter())
        .filter(|entry| entry.state == EntryState::Queued)
}

/// A blocker of a waiting entry, with the space the entry starts in or
/// opens once it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingBlocker {
    pub entry: QueueEntryId,
    pub space: Option<SpaceId>,
    pub kind: BlockerKind,
    pub target: String,
}

/// Each blocker of the waiting entries, in queue order.
pub fn waiting_on(state: &State) -> Vec<WaitingBlocker> {
    let mut blockers = Vec::new();
    for entry in waiting_entries(state) {
        blockers.extend(
            records::of_entry(state, &entry.id)
                .into_iter()
                .map(|blocker| WaitingBlocker {
                    entry: entry.id.clone(),
                    space: entry.space_id.clone(),
                    kind: blocker.kind,
                    target: blocker.target.clone(),
                }),
        );
    }
    blockers
}

/// The blockers besides its setup of the launch waiting to open
/// `workspace`, if one does.
fn opening_blockers(state: &State, workspace: &SpaceId) -> Option<Vec<Recorded>> {
    let launch = (shoal_store::agent_queue::of_space(state, workspace).into_iter())
        .find(|entry| entry.kind() == QueueKind::Launch && entry.state == EntryState::Queued)?;
    let (entry, repository) = (&launch.id, launch.repository_id.as_ref()?);
    let recorded = (records::of_entry(state, entry).into_iter())
        .filter(|blocker| blocker.kind != BlockerKind::Setup)
        .map(|blocker| Recorded {
            repository: Some(repository.clone()),
            kind: blocker.kind,
            target: blocker.target.clone(),
        })
        .collect();
    Some(recorded)
}

/// The name of queue entry `id`, while it is queued or starting.
fn launch_name(state: &State, id: &str) -> Option<String> {
    let record = super::store::record::get(state, &QueueEntryId::from(id.to_owned()))?;
    Some(record.entry().name.to_string())
}

/// The issues, PRs and CI runs queued launches wait for.
fn forge_blockers(state: &State) -> HashSet<Target> {
    let forge = [BlockerKind::Issue, BlockerKind::Pr, BlockerKind::CiRun];
    (records::all(state))
        .filter(|blocker| forge.contains(&blocker.kind))
        .map(|blocker| (blocker.kind, blocker.target.clone()))
        .collect()
}

fn forget_blockers(db: &Write<'_>, cleared: &[Target]) {
    for (kind, target) in cleared {
        records::forget(db, *kind, target);
    }
}

struct CheckedBlocker {
    target: String,
    progress: Progress,
}

fn launch_readiness(groups: &[Vec<String>], blockers: Vec<CheckedBlocker>) -> Readiness {
    let free = groups.iter().any(|group| {
        !blockers.iter().any(|blocker| {
            matches!(
                blocker.progress,
                Progress::Waiting(_) | Progress::Removed(_)
            ) && group.contains(&blocker.target)
        })
    });
    let required = blockers
        .into_iter()
        .filter(|blocker| !free || !groups.iter().any(|group| group.contains(&blocker.target)));
    readiness_of(required.map(|blocker| blocker.progress).collect())
}

/// Ready once nothing blocks it.
fn readiness_of(progress: Vec<Progress>) -> Readiness {
    let waiting: Vec<String> = (progress.into_iter())
        .filter_map(|blocker| match blocker {
            Progress::Complete | Progress::Done(_) => None,
            Progress::Waiting(label) => Some(label),
            Progress::Removed(id) => Some(format!("removed {id}")),
        })
        .collect();
    match waiting.is_empty() {
        true => Readiness::Ready,
        false => Readiness::Waiting(waiting),
    }
}

#[cfg(test)]
mod tests;
