mod root_moves;

use crate::Spaces;
use crate::daemon::Daemon;
use crate::daemon::Records;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::space_records::SpaceRow;
use shoal_store::{Read, State, Write};
use std::path::{Path, PathBuf};

use anyhow::{Result, bail, ensure};

use crate::{
    model::{Repository, Space, SpaceLinks, SpaceRepository, Workdir},
    start_plan::Planned,
    {events, spaces, store},
};
use shoal_core::tmp_dirs;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::space_state::{SpaceSnapshot, SpaceState};

impl Spaces {
    pub async fn record_space_without_worktree(
        &self,
        daemon: &dyn Daemon,
        repository: Option<crate::repository::Selector>,
        new: NewSpaceRecord,
    ) -> Result<Space> {
        self.record_started_chat(daemon, repository, new, StartedWith::default())
            .await
    }

    pub(crate) async fn record_started_chat(
        &self,
        daemon: &dyn Daemon,
        repository: Option<crate::repository::Selector>,
        new: NewSpaceRecord,
        StartedWith { labels, worktree }: StartedWith,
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
        let (workplace, base) = match worktree {
            Planned::Opens(worktree) => (workplace.in_worktree(worktree), None),
            Planned::Left { base } => (workplace, base),
        };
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
            usage: None,
            job: None,
        };
        let kept = KeptWith { priority, base };
        (self.record_in_workplace(daemon, chat, workplace, parent, kept, origin)).await
    }

    pub(crate) async fn record_in_workplace(
        &self,
        daemon: &dyn Daemon,
        space: Space,
        workplace: Workplace,
        parent: SpaceId,
        KeptWith { priority, base }: KeptWith,
        place: Option<crate::sessions::Origin>,
    ) -> Result<Space> {
        ensure!(
            !daemon.queue().agents_suspended(),
            "Shoal is stopping work for a shutdown or a daemon stop; start the space once it is over"
        );
        let below = (
            self.parent_link(daemon, parent).await?,
            [self.space_removals.clone(), self.completed_owners.clone()],
        );
        let (records, worktree) = (self.records.clone(), workplace.worktree.clone());
        let (space, follow_ups) = self
            .store
            .write(move |tx| {
                let (space, follow_ups) = insert(tx, &*records, space, below, worktree.as_ref())?;
                if let Some(priority) = priority {
                    super::spaces::priority::set(tx, &space.id, priority);
                }
                if let Some(base) = base {
                    super::spaces::start_base::record(tx, &space.id, base);
                }
                Ok((space, follow_ups))
            })
            .await?;
        self.follow_up(daemon, follow_ups).await?;
        let space = (self.give_tmp_dir(space, workplace.repository.as_ref())).await?;
        if let Some(place) = place {
            daemon.places().take_chat_place(&space.id, place).await?;
        }
        Ok(space)
    }

    /// The temporary directory stays the space's own when `root_dir` changes
    /// later. Such a space is recorded under the registry claim, so a root
    /// move, which holds it, finds the space before it clears `root_dir`.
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

    /// Forgets a chat whose start failed before its agent ran.
    pub(crate) async fn forget_failed_start(&self, id: &SpaceId, failure: String) -> Result<()> {
        let id = id.clone();
        (self.store)
            .write(move |tx| forget_unstarted(tx, &id, &failure))
            .await
    }

    /// A chat that cannot have a temporary directory never ran, so it is
    /// forgotten.
    async fn give_tmp_dir(
        &self,
        mut chat: Space,
        repository: Option<&Repository>,
    ) -> Result<Space> {
        match self.space_tmp_dir(repository, &chat) {
            Ok(tmp_dir) => {
                chat.tmp_dir = tmp_dir;
                Ok(chat)
            }
            Err(error) => {
                (self.forget_failed_start(&chat.id, format!("{error:#}"))).await?;
                Err(error)
            }
        }
    }

    pub async fn chats(&self) -> Result<Vec<Space>> {
        let (owner, records) = (self.root_dir_owner(), self.records.clone());
        let recorded = self
            .store
            .read(move |tx| recorded_within(tx, &*records, &owner, None))
            .await?;
        Ok(crate::spaces::sessions::with_agents(recorded))
    }

    pub async fn space_repository(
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

    pub async fn checkout_path(
        &self,
        daemon: &dyn Daemon,
        chat: &Space,
    ) -> Result<std::path::PathBuf> {
        match (
            self.space_repository(daemon, chat).await?,
            chat.workdir.root_dir(),
        ) {
            (Some(repository), _) => Ok(repository.path),
            (None, Some(root_dir)) => Ok(root_dir.to_owned()),
            (None, None) => self.config.current().root_dir(&self.paths),
        }
    }

    /// No other daemon uses or sweeps this layout. No chat without a repository
    /// starts while `root_dir` is not valid either.
    pub fn outside_tmp_layout(&self) -> Option<tmp_dirs::Layout> {
        let root_dir = self.config.current().root_dir(&self.paths).ok()?;
        Some(tmp_dirs::Layout::outside_repositories(
            &root_dir,
            &self.root_dir_owner(),
        ))
    }

    /// Canonical, so every path to the state directory names the same owner of
    /// what the daemon keeps in `root_dir`.
    pub fn root_dir_owner(&self) -> std::path::PathBuf {
        std::fs::canonicalize(&self.paths.state).unwrap_or_else(|_| self.paths.state.clone())
    }

    pub fn space_tmp_dir(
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
        token.context("no such space")
    }
}

pub struct NewSpaceRecord {
    pub name: SpaceName,
    pub agent: crate::agent::Agent,
    pub mode: crate::config::modes::ModeName,
    pub narrowing: crate::config::permissions::PermissionsConfig,
    pub origin: Option<crate::sessions::Origin>,
    pub parent: SpaceId,
    pub priority: Option<shoal_protocol::priority::Priority>,
    pub disposable: bool,
    pub pooled: Option<shoal_protocol::launches::PooledSpace>,
}

#[derive(Default)]
pub(crate) struct StartedWith {
    pub labels: shoal_protocol::labels::Labels,
    pub worktree: Planned<WorktreeId>,
}

/// What is recorded beside a new space, in its transaction.
#[derive(Default)]
pub(crate) struct KeptWith {
    pub priority: Option<shoal_protocol::priority::Priority>,
    pub base: Option<String>,
}

pub(crate) struct Workplace {
    repository: Option<Repository>,
    root_dir: Option<PathBuf>,
    _registry: Option<shoal_daemon_base::claims::Claim>,
    worktree: Option<WorktreeId>,
}

impl Workplace {
    pub(crate) fn in_worktree(self, worktree: WorktreeId) -> Self {
        Self {
            worktree: Some(worktree),
            ..self
        }
    }

    pub(crate) fn workdir(&self) -> Result<Workdir> {
        Ok(match (&self.repository, &self.root_dir) {
            (Some(repository), _) => Workdir::Checkout {
                path: repository.path.clone(),
            },
            (None, Some(root_dir)) => Workdir::RootDir {
                path: root_dir.clone(),
            },
            (None, None) => bail!("a space without a repository needs a root_dir"),
        })
    }
}

fn insert(
    tx: &Write<'_>,
    records: &dyn Records,
    mut chat: Space,
    (parent, held): (super::tree::Parent, [super::removing::Removing; 2]),
    worktree: Option<&WorktreeId>,
) -> Result<(Space, crate::follow_ups::FollowUps)> {
    ensure_repository_free(&tx.state(), chat.repository_id())?;
    if let Some(worktree) = worktree {
        ensure_worktree_unworked(&tx.state(), &chat.name, worktree)?;
    }
    super::tree::place_opened(tx, chat.repository_id(), &chat.id, &parent, &held)?;
    let (number, follow_ups) = spaces::records::record_opened(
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
        let hold = Some(crate::model::WorktreeHold::default());
        crate::accesses::records::grant(tx, &chat.id, worktree, crate::model::Access::Write, hold);
    }
    shoal_coordination::scope::tokens::issue_agent(tx, &chat.id)?;
    chat.parent = super::tree::parent(&tx.read(), &chat.id)?;
    chat.number = number;
    Ok((chat, follow_ups))
}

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

pub(crate) fn recorded_chat(
    db: &Read<'_>,
    records: &dyn Records,
    owner: &Path,
    id: &SpaceId,
) -> Result<Option<Space>> {
    let recorded = recorded(db, records, owner, Rows::Chat(id))?;
    Ok(recorded.into_iter().next())
}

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

#[derive(Clone, Copy)]
enum Rows<'a> {
    /// Leaves out the built-in spaces: they hold no work of their own, so
    /// operations on spaces never reach them.
    Chats {
        root: Option<&'a SpaceId>,
    },
    Chat(&'a SpaceId),
    BuiltIn {
        workdir: &'a Path,
    },
}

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

fn recorded_rows(
    db: &Read<'_>,
    records: &dyn Records,
    owner: &Path,
    rows: Rows<'_>,
) -> Result<Vec<Space>> {
    let state = db.state();
    let mut spaces: Vec<&SpaceRow> = match rows {
        Rows::Chat(id) => shoal_store::spaces::space(state, id).into_iter().collect(),
        Rows::Chats { root: Some(root) } => {
            let reached = super::tree::subtree(state, root);
            (shoal_store::spaces::space_rows(state))
                .filter(|space| reached.contains(&space.id))
                .collect()
        }
        Rows::Chats { root: None } | Rows::BuiltIn { .. } => {
            shoal_store::spaces::space_rows(state).collect()
        }
    };
    let built_in = matches!(rows, Rows::BuiltIn { .. });
    spaces.retain(|space| {
        space.id.is_built_in() == built_in && !shoal_store::spaces::has_worktree(state, &space.id)
    });
    spaces.sort_by_key(|space| (space.record.created_at, space.number));
    (spaces.into_iter())
        .map(|space| {
            let mut chat = chat(state, space, owner, &rows)?;
            spaces::load_shared(db, &mut chat)?;
            spaces::load_recorded(state, records, &mut chat)?;
            Ok(chat)
        })
        .collect()
}

fn chat(state: &State, space: &SpaceRow, owner: &Path, rows: &Rows<'_>) -> Result<Space> {
    let id = space.id.clone();
    let repository_id = space.repository_id.clone();
    let root_dir = space.root_dir.clone();
    let repository = (repository_id.as_ref()).and_then(|id| store::repository(state, id));
    let tmp_dir = match &repository_id {
        Some(repository_id) => repository.as_ref().map(|repository| {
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
            Rows::Chat(_) | Rows::Chats { .. } => self::workdir(repository.as_ref(), root_dir)?,
        },
        agent: None,
        started_at: stored.created_at,
        tmp_dir,
        completion,
        disposable: space.disposable,
        instead: crate::model::Instead { task: space.task },
        coordinator_state: None,
        space_state: SpaceState::of(&SpaceSnapshot::chat()),
        usage: None,
        job: None,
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
        let error = anyhow::anyhow!("a space without a repository records no root_dir");
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Null, error.into())
    })?;
    Ok(Workdir::RootDir { path })
}

fn forget_unstarted(tx: &Write<'_>, id: &SpaceId, error: &str) -> Result<()> {
    let unstarted = store::spaces::lacks_worktree(&tx.state(), id)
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
