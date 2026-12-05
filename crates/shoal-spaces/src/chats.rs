//! The records of chats and the directories they run in. See
//! `docs/design/chats.md`.
mod root_moves;

use crate::Spaces;
use crate::daemon::Daemon;
use crate::daemon::Records;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_store::Write;
use shoal_store::among::Among;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    fsutil::off_runtime,
    model::{
        Repository, Space, SpaceLinks, SpaceRef, SpaceRepository, Workdir, Workspace, WorkspaceRef,
    },
    {events, spaces, store},
};
use shoal_core::tmp_dirs;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::space_state::{SpaceSnapshot, SpaceState};

impl Spaces {
    /// A chat in `workspace` requires the workspace to be ready. Without a
    /// repository or workspace, the chat runs in `root_dir`.
    pub async fn start_new_chat(
        &self,
        daemon: &dyn Daemon,
        repository: Option<crate::repository::Selector>,
        workspace: Option<&SpaceSelector>,
        mut new: NewChat,
    ) -> Result<Space> {
        new.name = new.name.checked()?;
        let workspace = match workspace {
            Some(selector) => Some(self.chat_workspace(daemon, selector).await?),
            None => None,
        };
        let repository = match (&workspace, repository) {
            (Some(workspace), _) => Some(workspace.repository_id().clone()),
            (None, Some(repository)) => {
                Some(daemon.repositories().repository(repository).await?.id)
            }
            (None, None) => None,
        };
        self.record_new_chat(daemon, repository, workspace.as_ref(), new)
            .await
    }

    /// Refuses a named `parent` that is the workspace the chat runs in. The
    /// chat is not that workspace's child: its threads would go to the
    /// workspace's agent while the user attends the chat.
    pub async fn ensure_parent_not_host(
        &self,
        daemon: &dyn Daemon,
        workspace: Option<&SpaceSelector>,
        parent: Option<&SpaceSelector>,
    ) -> Result<()> {
        let (Some(workspace), Some(parent)) = (workspace, parent) else {
            return Ok(());
        };
        let host = self.workspace(workspace).await?;
        let parent = self.parent_space_id(daemon, Some(parent)).await?;
        ensure!(
            parent.as_ref() != Some(&host.id),
            "a chat in the worktree of {} cannot go below it; name another --parent",
            host.name
        );
        Ok(())
    }

    /// Refuses the workspace unless it is ready and its worktree is there and
    /// verified as its own.
    pub async fn chat_workspace(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Workspace> {
        let workspace = self.workspace(selector).await?;
        ensure!(
            workspace.state == crate::state::WorkspaceState::Ready,
            "workspace {} is {}, and a chat runs only in a ready workspace",
            workspace.name,
            workspace.state
        );
        let path = &workspace.path;
        ensure!(
            self.file_access
                .checked(&self.notifications, path, off_runtime::is_dir(path))
                .await?,
            "the worktree of workspace {} is missing at {}",
            workspace.name,
            path.display()
        );
        self.file_access
            .checked(
                &self.notifications,
                path,
                self.verify_worktree(daemon, &workspace),
            )
            .await?;
        Ok(workspace)
    }

    /// The parent must take a chat of that repository.
    pub async fn record_new_chat(
        &self,
        daemon: &dyn Daemon,
        repository: Option<RepositoryId>,
        workspace: Option<&Workspace>,
        new: NewChat,
    ) -> Result<Space> {
        let NewChat {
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
        let home = self.reserve_chat_home(daemon, repository).await?;
        let started_at = crate::time::UnixTime::now();
        let (id, number) = match pooled {
            Some(pooled) => (pooled.id, pooled.number),
            None => (SpaceId::generate(), SpaceNumber::default()),
        };
        let chat = Space {
            id,
            number,
            repository: (home.repository.as_ref())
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
            workdir: home.workdir(workspace)?,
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
        self.record_chat(daemon, chat, home, parent, priority, origin)
            .await
    }

    /// A chat without a repository goes back into the `root_dir` it ran in.
    pub async fn record_restored_chat(
        &self,
        daemon: &dyn Daemon,
        chat: Space,
        parent: Option<SpaceId>,
    ) -> Result<Space> {
        let home = match chat.repository_id() {
            Some(id) => ChatHome {
                repository: Some(
                    daemon
                        .repositories()
                        .repository(crate::repository::Selector::from(id))
                        .await?,
                ),
                root_dir: None,
                _registry: None,
            },
            None => ChatHome {
                repository: None,
                root_dir: chat.workdir.root_dir().map(Into::into),
                _registry: Some(self.claims.registry().await?),
            },
        };
        self.record_chat(daemon, chat, home, parent, None, None)
            .await
    }

    async fn record_chat(
        &self,
        daemon: &dyn Daemon,
        chat: Space,
        home: ChatHome,
        parent: Option<SpaceId>,
        priority: Option<shoal_schedule::priority::Priority>,
        place: Option<crate::sessions::Origin>,
    ) -> Result<Space> {
        ensure!(
            !daemon.queue().agents_suspended(),
            "Shoal is stopping work for a shutdown or a daemon stop; start the chat once it is over"
        );
        let below = (self.parent_link(daemon, parent).await?)
            .map(|parent| (parent, self.space_removals.clone()));
        let records = self.records.clone();
        let chat = self
            .store
            .write(move |tx| {
                let chat = insert(tx, &*records, chat, below)?;
                if let Some(priority) = priority {
                    super::spaces::priority::set(tx, &chat.id, priority)?;
                }
                Ok(chat)
            })
            .await?;
        let chat = (self.give_tmp_dir(chat, home.repository.as_ref())).await?;
        if let Some(place) = place {
            daemon.places().take_chat_place(&chat.id, place).await?;
        }
        Ok(chat)
    }

    /// A chat without a repository keeps its temporary directory in the
    /// configured `root_dir`, which stays its own when `root_dir` changes
    /// later. Such a chat is recorded under the registry claim, so a root
    /// move, which holds it, finds the chat before it clears `root_dir`.
    async fn reserve_chat_home(
        &self,
        daemon: &dyn Daemon,
        repository: Option<RepositoryId>,
    ) -> Result<ChatHome> {
        Ok(match repository {
            Some(id) => ChatHome {
                repository: Some(
                    daemon
                        .repositories()
                        .repository(crate::repository::Selector::from(&id))
                        .await?,
                ),
                root_dir: None,
                _registry: None,
            },
            None => ChatHome {
                repository: None,
                _registry: Some(self.claims.registry().await?),
                root_dir: Some(self.config.current().root_dir(&self.paths)?),
            },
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

    pub async fn chats_in(&self, id: &SpaceId) -> Result<Vec<SpaceRef>> {
        let id = id.to_owned();
        self.store
            .read(move |db| {
                let chats = db
                    .prepare("SELECT id,record FROM spaces WHERE within_id=?1")?
                    .query_map([id], |row| {
                        Ok(SpaceRef {
                            id: row.get("id")?,
                            name: shoal_store::space_records::name(row, "record")?,
                            worktree: None,
                        })
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                Ok(super::tree::by_name(chats))
            })
            .await
    }

    /// The workspace whose worktree the space runs in, when it is a chat
    /// there.
    pub async fn chat_home(&self, id: &SpaceId) -> Result<Option<SpaceId>> {
        let id = id.to_owned();
        self.store
            .read(move |db| {
                Ok(
                    (db.query_row("SELECT within_id FROM spaces WHERE id=?1", [id], |row| {
                        row.get(0)
                    }))
                    .optional()?
                    .flatten(),
                )
            })
            .await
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
        let id = id.to_owned();
        let token = (self.store)
            .read(move |db| shoal_coordination::scope::tokens::agent_token(db, &id))
            .await?;
        token.context("no such chat")
    }
}

pub struct NewChat {
    pub name: SpaceName,
    pub agent: crate::agent::Agent,
    pub mode: crate::config::modes::ModeName,
    /// The permissions `--permission` gives the agent, whatever its mode
    /// gives.
    pub narrowing: crate::config::permissions::PermissionsConfig,
    pub origin: Option<crate::sessions::Origin>,
    pub parent: Option<SpaceId>,
    pub priority: Option<shoal_schedule::priority::Priority>,
    /// Whether its removal keeps nothing for `shoal restore`.
    pub disposable: bool,
    /// The space of a pooled start, whose ID and number it takes.
    pub pooled: Option<shoal_protocol::launches::PooledSpace>,
}

struct ChatHome {
    repository: Option<Repository>,
    root_dir: Option<std::path::PathBuf>,
    _registry: Option<shoal_daemon_base::claims::Claim>,
}

impl ChatHome {
    fn workdir(&self, workspace: Option<&Workspace>) -> Result<Workdir> {
        Ok(match (workspace, &self.repository, &self.root_dir) {
            (Some(workspace), ..) => Workdir::Worktree {
                workspace: workspace.reference(),
                path: workspace.path.clone(),
            },
            (None, Some(repository), _) => Workdir::Checkout {
                path: repository.path.clone(),
            },
            (None, None, Some(root_dir)) => Workdir::RootDir {
                path: root_dir.clone(),
            },
            (None, None, None) => bail!("a chat without a repository needs a root_dir"),
        })
    }
}

/// Refuses a repository or workspace that is being removed, and a parent
/// that cannot take the chat or is a chat being removed.
fn insert(
    tx: &Write<'_>,
    records: &dyn Records,
    mut chat: Space,
    parent: Option<(super::tree::Parent, super::removing::Removing)>,
) -> Result<Space> {
    let workspace = chat.workdir.workspace().map(|workspace| &workspace.id);
    ensure_place_free(tx, chat.repository_id(), workspace)?;
    // Check the parent with the record, so a removal that began while the
    // start waited either finds the chat below the parent or refuses it.
    // Record the chat first, so that its start names it.
    if let Some((parent, removing)) = &parent {
        ensure!(
            !removing.reserved(&parent.id),
            "{} is being removed",
            parent.id
        );
        super::tree::place_below(tx, chat.repository_id(), &chat.id, parent)?;
    }
    chat.number = spaces::records::record(
        tx,
        records,
        &spaces::records::NewSpace {
            id: &chat.id,
            repository_id: chat.repository_id(),
            name: &chat.name,
            number: SpaceNumber::default(),
            mode: chat.mode.as_ref(),
            narrowing: &chat.narrowing,
            created_at: chat.started_at,
            within: workspace,
            root_dir: chat.workdir.root_dir(),
            disposable: chat.disposable,
            hidden: false,
        },
    )?;
    shoal_coordination::scope::tokens::issue_agent(tx, &chat.id)?;
    if parent.is_some() {
        chat.parent = super::tree::parent(tx, &chat.id)?;
    }
    Ok(chat)
}

/// Refuses a repository being removed or moved, and a workspace that is not
/// ready, as it is not while it is being removed.
fn ensure_place_free(
    tx: &Connection,
    repository_id: Option<&RepositoryId>,
    workspace: Option<&SpaceId>,
) -> Result<()> {
    if let Some(repository_id) = repository_id {
        ensure!(
            !store::repository_removing(tx, repository_id)?,
            "the repository is being removed"
        );
        // A chat edits the checkout, which a move may be copying.
        store::ensure_repository_not_moving(tx, repository_id)?;
    }
    let Some(workspace) = workspace else {
        return Ok(());
    };
    let state: Option<crate::state::WorkspaceState> = tx
        .query_row(
            "SELECT state FROM workspaces WHERE id=?1",
            [workspace],
            |row| row.get(0),
        )
        .optional()?;
    match state {
        Some(crate::state::WorkspaceState::Ready) => Ok(()),
        Some(state) => {
            bail!("the chat's workspace is {state}, and a chat runs only in a ready one")
        }
        None => bail!("the chat's workspace was removed"),
    }
}

/// The space `id` when it has no worktree, without its agent.
pub(crate) fn recorded_chat(
    db: &Connection,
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
    db: &Connection,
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
    db: &Connection,
    records: &dyn Records,
    owner: &Path,
    root: Option<&SpaceId>,
) -> Result<Vec<(Space, spaces::sessions::StoredAgents)>> {
    (recorded(db, records, owner, Rows::Chats { root })?.into_iter())
        .map(|chat| {
            let stored = spaces::sessions::stored_agents(db, records, &chat.id)?;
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
    db: &Connection,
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
    db: &Connection,
    records: &dyn Records,
    owner: &Path,
    rows: Rows<'_>,
) -> Result<Vec<Space>> {
    let reached = match rows {
        Rows::Chats { root: Some(root) } => Some(super::tree::subtree(db, root)?),
        Rows::Chats { root: None } | Rows::BuiltIn { .. } => None,
    };
    let repositories: HashMap<RepositoryId, Repository> = (records.repositories().all(db)?)
        .into_iter()
        .map(|repository| (repository.id.clone(), repository))
        .collect();
    db.prepare(&format!(
        "SELECT space.id,space.repository_id,space.record AS space_record,
                    space.rowid AS position,
                    space_completion.record,
                    workspaces.id AS workspace_id,home.record AS home_record,
                    workspaces.branch,workspaces.path AS worktree,
                    space.number,space.root_dir,space.narrowing,space.disposable,
                    space.task
             FROM spaces space
                LEFT JOIN workspaces ON workspaces.id=space.within_id
                LEFT JOIN spaces home ON home.id=workspaces.id
                LEFT JOIN space_completion ON space_completion.space_id=space.id
             WHERE space.id NOT IN (SELECT id FROM workspaces) AND {}=?1",
        shoal_store::spaces::built_in("space.id")
    ))?
    .query_map(params![matches!(rows, Rows::BuiltIn { .. })], |row| {
        let id: SpaceId = row.get("id")?;
        let repository_id: Option<RepositoryId> = row.get("repository_id")?;
        let root_dir = row.get::<_, Option<String>>("root_dir")?.map(PathBuf::from);
        let repository = (repository_id.as_ref()).and_then(|id| repositories.get(id));
        let tmp_dir = match &repository_id {
            Some(repository_id) => repository.map(|repository| {
                tmp_dirs::Layout::new(&repository.workspaces_dir, repository_id).locate(&id)
            }),
            None => (root_dir.as_deref())
                .map(|root| tmp_dirs::Layout::outside_repositories(root, owner).locate(&id)),
        };
        let completion = crate::spaces::done::rows::completion(row).map_err(Into::into);
        let completion = crate::spaces::done::rows::shown(&id, completion);
        let stored = shoal_store::space_records::stored(row, "space_record")?;
        let chat = Space {
            hidden: stored.hidden,
            id,
            // The system space has no number, which 0 stands for.
            number: (row.get::<_, Option<SpaceNumber>>("number")?).unwrap_or_default(),
            repository: repository_id.map(SpaceRepository::without_worktree),
            name: stored.name,
            mode: stored.mode,
            narrowing: shoal_store::narrowing(row, "narrowing")?,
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
            workdir: match rows {
                Rows::BuiltIn { workdir } => Workdir::RootDir {
                    path: workdir.to_owned(),
                },
                Rows::Chats { .. } => self::workdir(row, repository, root_dir)?,
            },
            agent: None,
            started_at: stored.created_at,
            tmp_dir,
            completion,
            disposable: row.get("disposable")?,
            instead: crate::model::Instead {
                task: row.get("task")?,
            },
            coordinator_state: None,
            space_state: SpaceState::of(&SpaceSnapshot::chat()),
        };
        Ok((row.get::<_, i64>("position")?, chat))
    })?
    .collect::<rusqlite::Result<Vec<_>>>()
    .map(in_creation_order)?
    .into_iter()
    .filter(|chat| (reached.as_ref()).is_none_or(|reached| reached.contains(&chat.id)))
    .map(|mut chat| {
        spaces::load_shared(db, &mut chat)?;
        spaces::load_recorded(db, records, &mut chat)?;
        Ok(chat)
    })
    .collect()
}

/// The chats that run in the worktree of each workspace `among` covers
/// that has any.
pub fn chats_within_among(
    db: &Connection,
    among: &Among,
) -> Result<HashMap<SpaceId, Vec<SpaceId>>> {
    let sql = format!(
        "SELECT within_id,id FROM spaces WHERE {}",
        Among::condition("within_id")
    );
    let mut chats: HashMap<SpaceId, Vec<SpaceId>> = HashMap::new();
    let mut statement = db.prepare_cached(&sql)?;
    for row in statement.query_map([among], |row| Ok((row.get(0)?, row.get(1)?)))? {
        let (workspace, chat) = row?;
        chats.entry(workspace).or_default().push(chat);
    }
    Ok(chats)
}

/// The chats, each with the position of its row, in the order they were
/// created, those created at once in the order they were recorded.
fn in_creation_order(mut chats: Vec<(i64, Space)>) -> Vec<Space> {
    chats.sort_by_key(|(position, chat)| (chat.started_at, *position));
    chats.into_iter().map(|(_, chat)| chat).collect()
}

fn workdir(
    row: &rusqlite::Row<'_>,
    repository: Option<&Repository>,
    root_dir: Option<PathBuf>,
) -> rusqlite::Result<Workdir> {
    if let Some(id) = row.get::<_, Option<SpaceId>>("workspace_id")? {
        return Ok(Workdir::Worktree {
            workspace: WorkspaceRef {
                id,
                name: shoal_store::space_records::name(row, "home_record")?,
                branch: row.get("branch")?,
            },
            path: PathBuf::from(row.get::<_, String>("worktree")?),
        });
    }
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
    let unstarted =
        store::spaces::is_chat(tx, id)? && crate::executions::execution_count(tx, id, None)? == 0;
    if unstarted {
        let cause = crate::model::EventCause::StartFailed;
        let removal = shoal_store::journal::removal(tx, id)?;
        events::record(tx, id, removal, cause, Some(error))?;
        spaces::records::remove(tx, id)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
