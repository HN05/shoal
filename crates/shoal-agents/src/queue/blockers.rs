//! What blocks a queued launch, and when each blocker clears.
//! `docs/design/queue.md` gives the rules.
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::progress::Blocker;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::{Read, State, Write};
use std::collections::{HashMap, HashSet};

use anyhow::{Result, bail};
pub use shoal_daemon_base::blockers::{Lookup, Lookups, Readiness, Target};
use shoal_store::agent_queue::{EntryState, StoredQueueEntry};

use crate::Agents;
use crate::daemon::{Daemon, Records};
use crate::follow_ups::FollowUps;
use crate::model::Workspace;
use crate::state::BlockerKind;
use crate::state::QueueKind;

pub(crate) mod records;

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
/// in none.
pub fn record(
    db: &Write<'_>,
    records: &dyn Records,
    entry: &QueueEntryId,
    repository: Option<&RepositoryId>,
    blockers: &[Blocker],
) -> Result<()> {
    for blocker in blockers {
        let (kind, target) = match blocker {
            Blocker::Issue(url) => (BlockerKind::Issue, url.to_string()),
            Blocker::Pr(url) => (BlockerKind::Pr, url.to_string()),
            Blocker::CiRun(url) => (BlockerKind::CiRun, url.to_string()),
            Blocker::Space(selector) => {
                space(&db.read(), records, Some(entry), repository, selector)?
            }
        };
        records::add(db, entry, kind, &target);
    }
    Ok(())
}

/// Refuse the workspaces and queued launches of `blockers` that `repository`
/// lacks, or that do not exist for a launch in none.
fn ensure_spaces_exist(
    db: &Read<'_>,
    records: &dyn Records,
    repository: Option<&RepositoryId>,
    blockers: &[Blocker],
) -> Result<()> {
    for blocker in blockers {
        if let Blocker::Space(selector) = blocker {
            space(db, records, None, repository, selector)?;
        }
    }
    Ok(())
}

/// The space or queued launch of `repository`, other than `entry`, that
/// `selector` names, as [`selected`] finds it, refusing a space a move
/// takes.
fn space(
    db: &Read<'_>,
    records: &dyn Records,
    entry: Option<&QueueEntryId>,
    repository: Option<&RepositoryId>,
    selector: &str,
) -> Result<(BlockerKind, String)> {
    let (kind, target) = selected(db, records, entry, repository, selector)?;
    if kind == BlockerKind::Space {
        let moving = records.spaces().moving_spaces(db.state());
        crate::moving::ensure_waitable(db, &moving, &SpaceId::from(target.clone()))?;
    }
    Ok((kind, target))
}

/// The space or queued launch of `repository`, other than `entry`, that
/// `selector` names, of any repository for a launch in none, as a space's
/// own blockers are. A launch that already opened its workspace stands for
/// that workspace.
fn selected(
    db: &Read<'_>,
    records: &dyn Records,
    entry: Option<&QueueEntryId>,
    repository: Option<&RepositoryId>,
    selector: &str,
) -> Result<(BlockerKind, String)> {
    let selected = match SpaceSelector::parse(selector) {
        Ok(selector) => records.spaces().selected_space(db, &selector)?,
        Err(_) => None,
    };
    if let Some(id) = selected
        && space_of(db.state(), &id, repository)
    {
        return Ok((BlockerKind::Space, id.into()));
    }
    let selected_id = QueueEntryId::from(selector.to_owned());
    let launch = shoal_store::agent_queue::get(db.state(), &selected_id).filter(|launch| {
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
        repository: Option<&RepositoryId>,
        blockers: Vec<Blocker>,
    ) -> Result<()> {
        let (repository, records) = (repository.cloned(), self.records.clone());
        self.store
            .read(move |db| ensure_spaces_exist(db, &*records, repository.as_ref(), &blockers))
            .await
    }

    /// The readiness of each waiting launch with blockers, by entry ID.
    pub async fn blocker_readiness(
        &self,
        daemon: &dyn Daemon,
    ) -> Result<HashMap<QueueEntryId, Readiness>> {
        let recorded = self
            .store
            .read(|db| Ok(waiting_blockers(db.state())))
            .await?;
        let mut readiness = HashMap::new();
        for (entry, progress) in self.entry_progress(daemon, recorded).await? {
            readiness.insert(entry, readiness_of(progress));
        }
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
        let recorded = (self.store)
            .read(move |db| Ok(opening_blockers(db.state(), &workspace)))
            .await?;
        let Some(recorded) = recorded else {
            return Ok(None);
        };
        let mut progress = Vec::new();
        for blocker in &recorded {
            progress.push(self.progress(daemon, blocker).await?);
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
        self.follow_up(follow_ups);
        Ok(())
    }

    /// The progress of each entry's blockers, looking each one up once.
    async fn entry_progress(
        &self,
        daemon: &dyn Daemon,
        recorded: Vec<(QueueEntryId, Recorded)>,
    ) -> Result<HashMap<QueueEntryId, Vec<Progress>>> {
        let mut known = HashMap::new();
        let mut entries: HashMap<QueueEntryId, Vec<Progress>> = HashMap::new();
        for (entry, blocker) in recorded {
            let progress = match known.get(&blocker) {
                Some(progress) => progress,
                None => {
                    let found = self.progress(daemon, &blocker).await?;
                    known.entry(blocker).or_insert(found)
                }
            };
            entries.entry(entry).or_default().push(progress.clone());
        }
        Ok(entries)
    }

    async fn progress(&self, daemon: &dyn Daemon, blocker: &Recorded) -> Result<Progress> {
        let Recorded {
            repository,
            kind,
            target,
        } = blocker.clone();
        match kind {
            BlockerKind::Launch => {
                let name = (self.store)
                    .read(move |db| Ok(launch_name(db.state(), &target)))
                    .await?;
                Ok(name.map_or(Progress::Complete, Progress::Waiting))
            }
            BlockerKind::Space => {
                let id = SpaceId::from(target);
                let query = id.clone();
                match self
                    .store
                    .read(move |db| shoal_store::spaces::find_workspace(db.state(), &query))
                    .await?
                {
                    Some(workspace) => self.workspace_progress(daemon, workspace).await,
                    None => self.chat_progress(daemon, &id).await,
                }
            }
            // The row goes once the setup is done. Its workspace is the one
            // the launch opens, which the label calls `its`.
            BlockerKind::Setup => {
                let workspace = SpaceId::from(target);
                let exists = self
                    .store
                    .read(move |db| shoal_store::spaces::find_workspace(db.state(), &workspace))
                    .await?
                    .is_some();
                Ok(match exists {
                    true => Progress::Waiting("its setup".to_owned()),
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

    /// A chat is done once it records completion; one removed leaves
    /// nothing to wait for.
    async fn chat_progress(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<Progress> {
        Ok(match daemon.spaces().find_space(id).await? {
            Some(chat) if chat.completion.is_some() => Progress::Complete,
            Some(chat) => Progress::Waiting(chat.name.into()),
            None => Progress::Complete,
        })
    }

    /// What cleared the space or issue blocker `target` of a space in
    /// `repository`, as admission decides for a launch: a space done at its
    /// current HEAD or removed, or an issue done in a workspace that links
    /// it; none while it blocks, or for the other kinds, which only the
    /// forge clears.
    pub async fn cleared_locally(
        &self,
        daemon: &dyn Daemon,
        repository: Option<&RepositoryId>,
        kind: BlockerKind,
        target: &str,
    ) -> Result<Option<String>> {
        if !matches!(kind, BlockerKind::Space | BlockerKind::Issue) {
            return Ok(None);
        }
        let recorded = Recorded {
            repository: repository.cloned(),
            kind,
            target: target.to_owned(),
        };
        Ok(match self.progress(daemon, &recorded).await? {
            Progress::Complete => Some("it is done or removed".into()),
            Progress::Done(name) => Some(format!("{name} is done")),
            Progress::Waiting(_) => None,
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

/// The space the queued launch `id` starts its agent in, once it has one.
pub fn launch_space(state: &State, id: &str) -> Option<SpaceId> {
    let launch = shoal_store::agent_queue::get(state, &QueueEntryId::from(id.to_owned()))?;
    (launch.kind() == QueueKind::Launch)
        .then(|| launch.space_id.clone())
        .flatten()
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

/// Ready once nothing blocks it.
fn readiness_of(progress: Vec<Progress>) -> Readiness {
    let waiting: Vec<String> = (progress.into_iter())
        .filter_map(|blocker| match blocker {
            Progress::Complete | Progress::Done(_) => None,
            Progress::Waiting(label) => Some(label),
        })
        .collect();
    match waiting.is_empty() {
        true => Readiness::Ready,
        false => Readiness::Waiting(waiting),
    }
}
