//! The records of chats and the directories they run in. See
//! `docs/design/chats.md`.
mod root_moves;

use crate::Spaces;
use crate::daemon::Daemon;
use crate::daemon::Records;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::space_records::SpaceRow;
use shoal_store::{Read, State, Write};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail, ensure};

use crate::{
    model::{Repository, Space, SpaceLinks, SpaceRepository, Workdir},
    {events, spaces, store},
};
use shoal_core::tmp_dirs;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::space_state::{SpaceSnapshot, SpaceState};

impl Spaces {
    /// In its repository's checkout, else in `root_dir`. The parent must
    /// take a space of that repository.
    pub async fn record_space_without_worktree(
        &self,
        daemon: &dyn Daemon,
        repository: Option<crate::repository::Selector>,
        new: NewSpaceRecord,
    ) -> Result<Space> {
        self.record_labelled_chat(daemon, repository, new, Default::default())
            .await
    }

    pub(crate) async fn record_labelled_chat(
        &self,
        daemon: &dyn Daemon,
        repository: Option<crate::repository::Selector>,
        new: NewSpaceRecord,
        labels: shoal_protocol::labels::Labels,
    ) -> Result<Space> {
        let NewSpaceRecord {
            name,
            agent,
            mode,
            narrowing,
            origin,
            parent,
            priority,
            disposable,
            pooled,
        } = new;
        let name = name.checked()?;
        let workplace = self.reserve_workplace(daemon, repository, None).await?;
        let started_at = crate::time::UnixTime::now();
        let (id, number) = match pooled {
            Some(pooled) => (pooled.id, pooled.number),
            None => (SpaceId::generate(), SpaceNumber::default()),
        };
        let chat = Space {
            labels,
            id,
            number,
            repository: (workplace.repository.as_ref())
                .map(|repository| SpaceRepository::without_worktree(repository.id.clone())),
            name,
            mode: Some(mode),
            narrowing,
            links: SpaceLinks::default(),
            review: Vec::new(),
            holds: Vec::new(),
            agent_state: None,
            progress: None,
            sleep: None,
            wake_at: None,
            asleep: None,
            restart: None,
            parent: None,
            children: Vec::new(),
            accesses: Vec::new(),
            workdir: workplace.workdir()?,
            agent: Some(agent),
            started_at,
            tmp_dir: None,
            completion: None,
            disposable,
            hidden: false,
            instead: Default::default(),
            coordinator_state: None,
            space_state: SpaceState::of(&SpaceSnapshot::chat()),
        };
        (self.record_in_workplace(daemon, chat, workplace, parent, priority, origin)).await
    }

    /// Records `space`, which works in `workplace`, below `parent`.
    pub(crate) async fn record_in_workplace(
        &self,
        daemon: &dyn Daemon,
        space: Space,
        workplace: Workplace,
        parent: SpaceId,
        priority: Option<shoal_protocol::priority::Priority>,
        place: Option<crate::sessions::Origin>,
    ) -> Result<Space> {
        ensure!(
            !daemon.queue().agents_suspended(),
            "Shoal is stopping work for a shutdown or a daemon stop; start the chat once it is over"
        );
        let below = (
            self.parent_link(daemon, parent).await?,
            [self.space_removals.clone(), self.completed_owners.clone()],
        );
        let (records, worktree) = (self.records.clone(), workplace.worktree.clone());
        let space = self
            .store
            .write(move |tx| {
                let space = insert(tx, &*records, space, below, worktree.as_ref())?;
                if let Some(priority) = priority {
                    super::spaces::priority::set(tx, &space.id, priority);
                }
                Ok(space)
            })
            .await?;
        let space = (self.give_tmp_dir(space, workplace.repository.as_ref())).await?;
        if let Some(place) = place {
            daemon.places().take_chat_place(&space.id, place).await?;
        }
        Ok(space)
    }

    /// A space without a repository runs in `root_dir`, which a restore
    /// gives as the one it ran in, else in the configured one. It keeps its
    /// temporary directory there, which stays its own when `root_dir`
    /// changes later. Such a space is recorded under the registry claim, so
    /// a root move, which holds it, finds the space before it clears
    /// `root_dir`.
    pub(crate) async fn reserve_workplace(
        &self,
        daemon: &dyn Daemon,
        repository: Option<crate::repository::Selector>,
        root_dir: Option<PathBuf>,
    ) -> Result<Workplace> {
        Ok(match repository {
            Some(repository) => Workplace {
                repository: Some(daemon.repositories().repository(repository).await?),
                root_dir: None,
                _registry: None,
                worktree: None,
            },
            None => {
                let registry = self.claims.registry().await?;
                let root_dir = match root_dir {
                    Some(root_dir) => root_dir,
                    None => self.config.current().root_dir(&self.paths)?,
                };
                Workplace {
                    repository: None,
                    root_dir: Some(root_dir),
                    _registry: Some(registry),
                    worktree: None,
                }
            }
        })
    }

    /// Forgets a chat that cannot have a temporary directory: it never ran.
    async fn give_tmp_dir(
        &self,
        mut chat: Space,
        repository: Option<&Repository>,
    ) -> Result<Space> {
        match self.chat_tmp_dir(repository, &chat) {
            Ok(tmp_dir) => {
                chat.tmp_dir = tmp_dir;
                Ok(chat)
            }
            Err(error) => {
                let id = chat.id.clone();
                let failure = format!("{error:#}");
                (self.store)
                    .write(move |tx| forget_unstarted(tx, &id, &failure))
                    .await?;
                Err(error)
            }
        }
    }

    /// The spaces without a worktree, in start order, read in one
    /// transaction.
    pub async fn chats(&self) -> Result<Vec<Space>> {
        let (owner, records) = (self.root_dir_owner(), self.records.clone());
        let recorded = self
            .store
            .read(move |tx| recorded_within(tx, &*records, &owner, None))
            .await?;
        Ok(crate::spaces::sessions::with_agents(recorded))
    }

    pub async fn chat_repository(
        &self,
        daemon: &dyn Daemon,
        chat: &Space,
    ) -> Result<Option<Repository>> {
        match chat.repository_id() {
            Some(id) => Ok(Some(
                daemon
                    .repositories()
                    .repository(crate::repository::Selector::from(id))
                    .await?,
            )),
            None => Ok(None),
        }
    }

    /// The checkout of the chat's repository, or the `root_dir` a chat
    /// without a repository started in.
    pub async fn chat_checkout_path(
        &self,
        daemon: &dyn Daemon,
        chat: &Space,
    ) -> Result<std::path::PathBuf> {
        match (
            self.chat_repository(daemon, chat).await?,
            chat.workdir.root_dir(),
        ) {
            (Some(repository), _) => Ok(repository.path),
            (None, Some(root_dir)) => Ok(root_dir.to_owned()),
            (None, None) => self.config.current().root_dir(&self.paths),
        }
    }

    /// No other daemon uses or sweeps this layout. None while `root_dir` is
    /// not valid; no chat without a repository starts then either.
    pub fn outside_tmp_layout(&self) -> Option<tmp_dirs::Layout> {
        let root_dir = self.config.current().root_dir(&self.paths).ok()?;
        Some(tmp_dirs::Layout::outside_repositories(
            &root_dir,
            &self.root_dir_owner(),
        ))
    }

    /// Canonical, so every path to the state directory names the same owner
    /// of what the daemon keeps in `root_dir`.
    pub fn root_dir_owner(&self) -> std::path::PathBuf {
        std::fs::canonicalize(&self.paths.state).unwrap_or_else(|_| self.paths.state.clone())
    }

    /// Creates the directory when it is missing.
    pub fn chat_tmp_dir(
        &self,
        repository: Option<&Repository>,
        chat: &Space,
    ) -> Result<Option<std::path::PathBuf>> {
        (self.tmp_layout(repository, chat.workdir.root_dir()))
            .map(|layout| layout.prepare(&chat.id))
            .transpose()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn chat_scope(
        &self,
        id: &SpaceId,
    ) -> Result<shoal_protocol::scope_tokens::ScopeToken> {
        use anyhow::Context as _;
        let token = shoal_coordination::scope::tokens::agent_token(&self.store.state(), id);
        token.context("no such chat")
    }
}

pub struct NewSpaceRecord {
    pub name: SpaceName,
    pub agent: crate::agent::Agent,
    pub mode: crate::config::modes::ModeName,
    /// The permissions `--permission` gives the agent, whatever its mode
    /// gives.
    pub narrowing: crate::config::permissions::PermissionsConfig,
    pub origin: Option<crate::sessions::Origin>,
    pub parent: SpaceId,
    pub priority: Option<shoal_protocol::priority::Priority>,
    /// Whether its removal keeps nothing for `shoal restore`.
    pub disposable: bool,
    /// The space of a pooled start, whose ID and number it takes.
    pub pooled: Option<shoal_protocol::launches::PooledSpace>,
}

/// Where a space without a worktree runs, reserved for its record.
pub(crate) struct Workplace {
    repository: Option<Repository>,
    root_dir: Option<PathBuf>,
    _registry: Option<shoal_daemon_base::claims::Claim>,
    /// A worktree of the repository that stayed, where the space works
    /// again with write access and a hold.
    worktree: Option<WorktreeId>,
}

impl Workplace {
    /// The same place, but working in `worktree`.
    pub(crate) fn in_worktree(self, worktree: WorktreeId) -> Self {
        Self {
            worktree: Some(worktree),
            ..self
        }
    }

    /// Its repository's checkout, else its `root_dir`.
    pub(crate) fn workdir(&self) -> Result<Workdir> {
        Ok(match (&self.repository, &self.root_dir) {
            (Some(repository), _) => Workdir::Checkout {
                path: repository.path.clone(),
            },
            (None, Some(root_dir)) => Workdir::RootDir {
                path: root_dir.clone(),
            },
            (None, None) => bail!("a chat without a repository needs a root_dir"),
        })
    }
}

/// Refuses a repository that is being removed, and a parent that cannot
/// take the chat or is a chat being removed.
fn insert(
    tx: &Write<'_>,
    records: &dyn Records,
    mut chat: Space,
    (parent, held): (super::tree::Parent, [super::removing::Removing; 2]),
    worktree: Option<&WorktreeId>,
) -> Result<Space> {
    ensure_repository_free(&tx.state(), chat.repository_id())?;
    if let Some(worktree) = worktree {
        ensure_worktree_unworked(&tx.state(), &chat.name, worktree)?;
    }
    super::tree::place_opened(tx, chat.repository_id(), &chat.id, &parent, &held)?;
    chat.number = spaces::records::record(
        tx,
        records,
        &spaces::records::NewSpace {
            id: &chat.id,
            repository_id: chat.repository_id(),
            labels: &chat.labels,
            name: &chat.name,
            number: SpaceNumber::default(),
            mode: chat.mode.as_ref(),
            narrowing: &chat.narrowing,
            created_at: chat.started_at,
            root_dir: chat.workdir.root_dir(),
            worktree,
            disposable: chat.disposable,
            hidden: false,
        },
    )?;
    if let Some(worktree) = worktree {
        crate::accesses::records::grant(tx, &chat.id, worktree, crate::model::Access::Write, true);
    }
    shoal_coordination::scope::tokens::issue_agent(tx, &chat.id)?;
    chat.parent = super::tree::parent(&tx.read(), &chat.id)?;
    Ok(chat)
}

/// Refuses to let `name` work again in `worktree` once it went, as with
/// the removal of its last holder, or while another space works there.
fn ensure_worktree_unworked(state: &State, name: &SpaceName, worktree: &WorktreeId) -> Result<()> {
    let row = store::spaces::worktree_row(state, worktree);
    let Some(row) = row else {
        bail!(
            "the worktree {name} worked in is gone; restore the space whose removal took it first"
        );
    };
    ensure!(
        row.state != crate::state::WorkspaceState::Removing,
        "the worktree {name} worked in is being removed; restore {name} again once that removal ends"
    );
    ensure!(
        store::spaces::working_in(state, worktree).next().is_none(),
        "another space works in the worktree {name} worked in"
    );
    Ok(())
}

/// Refuses a repository being removed or moved.
fn ensure_repository_free(state: &State, repository_id: Option<&RepositoryId>) -> Result<()> {
    if let Some(repository_id) = repository_id {
        ensure!(
            !store::repository_removing(state, repository_id),
            "the repository is being removed"
        );
        // A chat edits the checkout, which a move may be copying.
        store::ensure_repository_not_moving(state, repository_id)?;
    }
    Ok(())
}

/// The space `id` when it has no worktree, without its agent.
pub(crate) fn recorded_chat(
    db: &Read<'_>,
    records: &dyn Records,
    owner: &Path,
    id: &SpaceId,
) -> Result<Option<Space>> {
    let recorded = recorded(db, records, owner, Rows::Chats { root: Some(id) })?;
    Ok(recorded.into_iter().find(|chat| chat.id == *id))
}

/// The built-in spaces, space 0 and the system space, as a list of hidden
/// spaces shows them, working in `workdir`, the configured `root_dir`.
pub(crate) fn built_in_spaces(
    db: &Read<'_>,
    records: &dyn Records,
    owner: &Path,
    workdir: &Path,
) -> Result<Vec<Space>> {
    let recorded = recorded(db, records, owner, Rows::BuiltIn { workdir })?;
    ensure!(
        recorded.len() == SpaceId::BUILT_IN.len(),
        "the built-in spaces are not all recorded"
    );
    Ok(recorded)
}

/// `owner` owns the `root_dir` of a chat without a repository.
pub fn recorded_within(
    db: &Read<'_>,
    records: &dyn Records,
    owner: &Path,
    root: Option<&SpaceId>,
) -> Result<Vec<(Space, spaces::sessions::StoredAgents)>> {
    (recorded(db, records, owner, Rows::Chats { root })?.into_iter())
        .map(|chat| {
            let stored = spaces::sessions::stored_agents(db.state(), records, &chat.id)?;
            Ok((chat, stored))
        })
        .collect()
}

/// Which spaces without a worktree [`recorded`] reads.
#[derive(Clone, Copy)]
enum Rows<'a> {
    /// The chats and tasks' spaces, at or below `root` when it is given.
    /// The built-in spaces hold no work of their own, so operations on
    /// spaces never reach them.
    Chats { root: Option<&'a SpaceId> },
    /// The built-in spaces alone, which record no directory, working in
    /// `workdir`.
    BuiltIn { workdir: &'a Path },
}

/// Leaves out the agents, which [`Spaces::with_agents`] adds. `owner`, the
/// daemon's state directory, marks the temporary directory of a chat without
/// a repository in the `root_dir` it started in.
fn recorded(
    db: &Read<'_>,
    records: &dyn Records,
    owner: &Path,
    rows: Rows<'_>,
) -> Result<Vec<Space>> {
    let mut chats = recorded_rows(db, records, owner, rows)?;
    spaces::load_states(db, records, &mut chats)?;
    Ok(chats)
}

/// The spaces [`recorded`] lists, without their states.
fn recorded_rows(
    db: &Read<'_>,
    records: &dyn Records,
    owner: &Path,
    rows: Rows<'_>,
) -> Result<Vec<Space>> {
    let reached = match rows {
        Rows::Chats { root: Some(root) } => Some(super::tree::subtree(db.state(), root)),
        Rows::Chats { root: None } | Rows::BuiltIn { .. } => None,
    };
    let repositories: HashMap<RepositoryId, Repository> = (store::repositories(db.state()))
        .into_iter()
        .map(|repository| (repository.id.clone(), repository))
        .collect();
    let built_in = matches!(rows, Rows::BuiltIn { .. });
    let state = db.state();
    let mut spaces: Vec<&SpaceRow> = (shoal_store::spaces::space_rows(state))
        .filter(|space| space.id.is_built_in() == built_in)
        .filter(|space| !shoal_store::spaces::is_workspace(state, &space.id))
        .filter(|space| (reached.as_ref()).is_none_or(|reached| reached.contains(&space.id)))
        .collect();
    spaces.sort_by_key(|space| (space.record.created_at, space.number));
    (spaces.into_iter())
        .map(|space| {
            let mut chat = chat(state, space, &repositories, owner, &rows)?;
            spaces::load_shared(db, &mut chat)?;
            spaces::load_recorded(state, records, &mut chat)?;
            Ok(chat)
        })
        .collect()
}

/// The chat `space` records, without what it keeps beside its record.
fn chat(
    state: &State,
    space: &SpaceRow,
    repositories: &HashMap<RepositoryId, Repository>,
    owner: &Path,
    rows: &Rows<'_>,
) -> Result<Space> {
    let id = space.id.clone();
    let repository_id = space.repository_id.clone();
    let root_dir = space.root_dir.clone();
    let repository = (repository_id.as_ref()).and_then(|id| repositories.get(id));
    let tmp_dir = match &repository_id {
        Some(repository_id) => repository.map(|repository| {
            tmp_dirs::Layout::new(&repository.workspaces_dir, repository_id).locate(&id)
        }),
        None => (root_dir.as_deref())
            .map(|root| tmp_dirs::Layout::outside_repositories(root, owner).locate(&id)),
    };
    let completion = crate::spaces::done::rows::read(state, &id);
    let stored = &space.record;
    Ok(Space {
        labels: stored.labels.clone(),
        hidden: stored.hidden,
        id,
        // The system space has no number, which 0 stands for.
        number: space.number.unwrap_or_default(),
        repository: repository_id.map(SpaceRepository::without_worktree),
        name: stored.name.clone(),
        mode: stored.mode.clone(),
        narrowing: shoal_store::narrowings::assigned(space.narrowing.clone())?,
        links: SpaceLinks::default(),
        review: Vec::new(),
        holds: Vec::new(),
        agent_state: None,
        progress: None,
        sleep: None,
        wake_at: None,
        asleep: None,
        restart: None,
        parent: None,
        children: Vec::new(),
        accesses: Vec::new(),
        workdir: match rows {
            Rows::BuiltIn { workdir } => Workdir::RootDir {
                path: (*workdir).to_owned(),
            },
            Rows::Chats { .. } => self::workdir(repository, root_dir)?,
        },
        agent: None,
        started_at: stored.created_at,
        tmp_dir,
        completion,
        disposable: space.disposable,
        instead: crate::model::Instead { task: space.task },
        coordinator_state: None,
        space_state: SpaceState::of(&SpaceSnapshot::chat()),
    })
}

fn workdir(
    repository: Option<&Repository>,
    root_dir: Option<PathBuf>,
) -> rusqlite::Result<Workdir> {
    if let Some(repository) = repository {
        return Ok(Workdir::Checkout {
            path: repository.path.clone(),
        });
    }
    let path = root_dir.ok_or_else(|| {
        let error = anyhow::anyhow!("a chat without a repository records no root_dir");
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Null, error.into())
    })?;
    Ok(Workdir::RootDir { path })
}

/// Deletes the record of a chat whose start failed before it ran, and
/// journals that as a removed space.
fn forget_unstarted(tx: &Write<'_>, id: &SpaceId, error: &str) -> Result<()> {
    let unstarted = store::spaces::is_chat(&tx.state(), id)
        && crate::executions::execution_count(&tx.state(), id, None) == 0;
    if unstarted {
        let cause = crate::model::EventCause::StartFailed;
        let removal = shoal_store::journal::removal(&tx.read(), id)?;
        events::record(tx, id, removal, cause, Some(error))?;
        spaces::records::remove(tx, id)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
