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

/// The message waits for the agent's restore and so starts its turn there. The
/// restore may come while the space is still blocked, for an alert, which other
/// alerts then say.
pub const STOPPED_BLOCKED: &str =
    "Shoal stopped you once a turn ended while your work was blocked, and has restored you.";

#[derive(Debug, Clone)]
enum Progress {
    Complete,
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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Recorded {
    repository: Option<RepositoryId>,
    kind: BlockerKind,
    target: String,
}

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

fn space_elsewhere(elsewhere: &SpacesElsewhere, selector: &str) -> Option<(BlockerKind, String)> {
    let id = elsewhere.get(selector)?;
    Some((BlockerKind::Space, id.to_string()))
}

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

/// `None` as the repository finds those of any. A launch that already opened
/// its workspace stands for that workspace.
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

fn space_of(state: &State, id: &SpaceId, repository: Option<&RepositoryId>) -> bool {
    shoal_store::spaces::facts(state, id)
        .is_some_and(|space| repository.is_none_or(|own| space.repository.as_ref() == Some(own)))
}

pub fn wait_for_setup(db: &Write<'_>, entry: &QueueEntryId, workspace: &SpaceId) {
    records::add(db, entry, BlockerKind::Setup, workspace.as_str());
}

pub(super) fn release_setup_blockers(db: &Write<'_>, workspace: &SpaceId) -> FollowUps {
    records::forget(db, BlockerKind::Setup, workspace.as_str());
    FollowUps::wake_queue()
}

pub fn replace_launch(db: &Write<'_>, entry: &QueueEntryId, workspace: &SpaceId) {
    let from = (BlockerKind::Launch, entry.as_str());
    records::replace(db, from, (BlockerKind::Space, workspace.as_str()));
}

impl Agents {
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

    /// A launch here waits for any space of the hub, since the directory says
    /// how each stands. Refuses one the directory lists nowhere either.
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

    /// Leaves out the workspace's setup, which the setup's own preparation
    /// waits for. `None` when no launch waits there.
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
                Ok(match exists {
                    true => Progress::Waiting(self.setup_label(daemon, workspace).await?),
                    false => Progress::Complete,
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

    /// An open issue is done once any workspace that links it is done.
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

    /// A workspace is done at its current HEAD, and a chat once it records
    /// completion. `None` for a space this machine does not hold.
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

    pub async fn done_here(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        let progress = self.held_space_progress(daemon, id).await?;
        Ok(matches!(
            progress,
            Some(Progress::Done(_) | Progress::Complete)
        ))
    }

    /// Done only once its machine says it is done at its current HEAD, which
    /// the directory does not show.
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

    /// `None` while it blocks, or for the other kinds, which only the forge
    /// clears.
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

    pub async fn queued_forge_blockers(&self) -> Result<HashSet<Target>> {
        Ok(forge_blockers(&self.store.state()))
    }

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

    /// Admission reads it before this machine bids for them, and their claim
    /// once it won them.
    pub fn keep_pooled_forge_cleared(&self, waits: &PooledWaits, lookups: &Lookups) {
        self.agent_queue.keep_forge_cleared(waits, lookups);
    }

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

    /// Complete where a lookup here found its forge item cleared for that
    /// start.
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

fn forge_target(blocker: &Blocker) -> Option<Target> {
    Some(match blocker {
        Blocker::Issue(issue) => (BlockerKind::Issue, issue.to_string()),
        Blocker::Pr(url) => (BlockerKind::Pr, url.to_string()),
        Blocker::CiRun(url) => (BlockerKind::CiRun, url.to_string()),
        Blocker::Space(_) => return None,
    })
}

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

fn waiting_entries(state: &State) -> impl Iterator<Item = &StoredQueueEntry> {
    (shoal_store::agent_queue::all(state).into_iter())
        .filter(|entry| entry.state == EntryState::Queued)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingBlocker {
    pub entry: QueueEntryId,
    pub space: Option<SpaceId>,
    pub kind: BlockerKind,
    pub target: String,
}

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

fn launch_name(state: &State, id: &str) -> Option<String> {
    let record = super::store::record::get(state, &QueueEntryId::from(id.to_owned()))?;
    Some(record.entry().name.to_string())
}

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
