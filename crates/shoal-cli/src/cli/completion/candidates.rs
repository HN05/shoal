use shoal_protocol::reach::Question;
use std::{ffi::OsStr, future::Future, time::Duration};

use anyhow::{Context as _, Result};
use clap_complete::engine::CompletionCandidate;

use super::{
    decorate::{Target, one},
    typed::Typed,
};
use crate::scoping::Scoping;
use crate::{
    client::connection::CommandPaths,
    model::{Space, Spaces, Workspace},
    workspace_context::{ScopeOrder, WorkspaceContext},
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Kind;

pub(super) mod agents;
pub(super) mod coordination;
pub(super) mod leases;
pub(super) mod machines;
pub(super) mod repository;
pub(super) mod selectors;
pub(super) mod spaces;

impl Typed {
    pub(super) fn complete(&self, target: Target, current: &OsStr) -> Vec<CompletionCandidate> {
        let Some(current) = current.to_str() else {
            return vec![];
        };
        let target = match target {
            Target::RemovedSpaces => self.restore.target(),
            // Another space's thread or approval request follows its owner.
            Target::Threads if current.contains('/') => Target::Selectors(one(&[Kind::Thread])),
            Target::ApprovalRequests if current.contains('/') => {
                Target::Selectors(one(&[Kind::Approval]))
            }
            target => target,
        };
        if matches!(target, Target::Commands) {
            return self
                .command_names()
                .into_iter()
                .filter(|name| name.starts_with(current))
                .map(CompletionCandidate::new)
                .collect();
        }
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return vec![];
        };
        let mut values = match target {
            Target::Selectors(accepts) => selectors::words(accepts, current),
            Target::Leases(_) => leases::kinds(current),
            _ => Vec::new(),
        };
        let found = runtime.block_on(live(self.limit, self.candidates(target, current)));
        values.extend(found.unwrap_or_default());
        let workspaces = matches!(
            target,
            Target::Workspaces | Target::Spaces | Target::ResumeSpaces | Target::RemovedSpaces
        );
        values.retain(|value| {
            value.get_value().to_str().is_some_and(|s| {
                s.starts_with(current)
                    && !s.chars().any(char::is_control)
                    && !(workspaces && s != current && self.named.iter().any(|name| name == s))
            })
        });
        values.sort_by(|a, b| a.get_value().cmp(b.get_value()));
        values.dedup_by(|a, b| a.get_value() == b.get_value());
        values
    }

    async fn candidates(&self, target: Target, current: &str) -> Result<Vec<CompletionCandidate>> {
        if matches!(target, Target::Refs | Target::Branches) {
            let directory = self.directory.as_deref().context("no current directory")?;
            return repository::branch_candidates(directory, target).await;
        }
        let paths = self.paths()?;
        match target {
            Target::Repositories => {
                let repositories = crate::client::repositories::list(&paths).await?;
                Ok(repository::repository_candidates(&repositories, current))
            }
            Target::ApprovalRequests => coordination::approval_requests(&paths).await,
            Target::Threads => coordination::threads(&paths).await,
            Target::SurfaceActions => {
                let thread = self.thread.context("no thread typed")?;
                let chat = crate::env::own_space_without_worktree(&self.env).map(SpaceSelector::Id);
                coordination::surface_actions(&paths, thread, chat).await
            }
            Target::Reviews => coordination::reviews(&paths).await,
            Target::UnpublishedReviews => coordination::unpublished_reviews(&paths).await,
            Target::RemovedSpaces => spaces::removed(&paths).await,
            Target::QueueEntries => agents::queue_entries(&paths).await,
            Target::Checkpoints if let Some(source) = &self.copy => {
                agents::checkpoints(&paths, source).await
            }
            Target::Machines => machines::members(&paths).await,
            Target::Selectors(accepts) => self.selector_entities(&paths, accepts, current).await,
            Target::NewBlockers => self.new_blockers(&paths, current).await,
            Target::Leases(action) => {
                let threads = self.selector_entities(&paths, one(&[Kind::Thread]), current);
                let (leases, threads) =
                    tokio::join!(self.lease_paths(&paths, action, current), threads);
                let mut found = leases.unwrap_or_default();
                found.extend(threads.unwrap_or_default());
                Ok(found)
            }
            Target::KeptBranches => {
                repository::kept_branches(&paths, self.cleanup_repository.clone()).await
            }
            _ => self.space_candidates(&paths, target).await,
        }
    }

    async fn space_candidates(
        &self,
        paths: &CommandPaths,
        target: Target,
    ) -> Result<Vec<CompletionCandidate>> {
        let spaces = crate::client::spaces::list(paths, Question::Read).await?;
        let workspaces = spaces.clone().into_workspaces();
        let workspace = self.workspace(&workspaces);
        match target {
            Target::Workspaces | Target::Spaces => {
                self.live_spaces(paths, &workspaces, target).await
            }
            // As resume's picker, the spaces the caller controls.
            Target::ResumeSpaces => {
                let controlled = crate::client::spaces::list(paths, Question::Control).await?;
                spaces::resumable(paths, controlled.into_workspaces()).await
            }
            // An issue, PR or set names another space than the current one, which
            // only the daemon resolves.
            _ if self.daemon_resolves_target => Ok(vec![]),
            Target::BlockingWork => coordination::blocking_work(paths, &spaces).await,
            Target::Labels { removing } => {
                let context =
                    WorkspaceContext::from_directory(&workspaces, self.directory.as_deref());
                let space = own_space(
                    None,
                    crate::env::own_space_without_worktree(&self.env),
                    self.workspace_scoping(),
                    &context,
                );
                let space = if removing && self.label_target.is_none() {
                    self.workspace.clone().or(space)
                } else {
                    space
                };
                let names = crate::cli::ui::label_suggestions(
                    paths,
                    space,
                    self.directory.clone(),
                    self.label_target.as_ref(),
                    removing,
                    self.limit.remote(),
                )
                .await?;
                Ok(names.into_iter().map(CompletionCandidate::new).collect())
            }
            Target::Edits => {
                let context =
                    WorkspaceContext::from_directory(&workspaces, self.directory.as_deref());
                let own_chat = crate::env::own_space_without_worktree(&self.env);
                let scoping = self.workspace_scoping();
                let space = own_space(self.workspace.as_ref(), own_chat, scoping, &context);
                coordination::edits(paths, space).await
            }
            Target::LinkedIssues => {
                let space = (self.acting_space(self.workspace.as_ref(), &spaces))
                    .context("no current space")?;
                let repository = self.launched_in(paths, &spaces).await?;
                match offers_own_issues(space.repository_id(), repository.as_ref()) {
                    true => Ok(coordination::linked_issue_candidates(&space.links)),
                    false => Ok(vec![]),
                }
            }
            Target::AttachedFiles | Target::AttachedFileIds => {
                let typed = self.from.as_ref().or(self.workspace.as_ref());
                let acting = self.acting_space(typed, &spaces);
                let space = files_space(typed, acting).context("no current space")?;
                coordination::attached_files(paths, space, target).await
            }
            Target::SavedExecutions | Target::DiscardableExecutions | Target::Sessions => {
                let space = (self.acting_space(self.workspace.as_ref(), &spaces))
                    .context("no current space")?;
                match target {
                    Target::Sessions => agents::sessions(paths, &space.id).await,
                    _ => agents::saved_executions(paths, &space.id, target).await,
                }
            }
            Target::Blockers => {
                let space = (self.acting_space(self.workspace.as_ref(), &spaces))
                    .context("no current space")?;
                coordination::blockers(paths, SpaceSelector::id(&space.id), self.step).await
            }
            _ => {
                let workspace = workspace.context("no current workspace")?;
                self.workspace_candidates(paths, &workspace.id, target)
                    .await
            }
        }
    }

    async fn workspace_candidates(
        &self,
        paths: &CommandPaths,
        workspace: &SpaceId,
        target: Target,
    ) -> Result<Vec<CompletionCandidate>> {
        let selector = SpaceSelector::id(workspace);
        match target {
            Target::Checkpoints => agents::checkpoints(paths, &selector).await,
            Target::RunningDemos => agents::running_demos(paths, selector).await,
            Target::SimulatorRuntimes | Target::SimulatorDevices => {
                leases::simulator_inventory(paths, workspace, target).await
            }
            _ => self.lease_names(paths, workspace, target).await,
        }
    }

    async fn launched_in(
        &self,
        paths: &CommandPaths,
        spaces: &Spaces,
    ) -> Result<Option<RepositoryId>> {
        let named = self.named_repository(paths).await?;
        let launch = [&self.in_workspace, &self.parent, &self.copy].map(Option::as_ref);
        launch_repository(named, launch, spaces)
    }

    async fn named_repository(&self, paths: &CommandPaths) -> Result<Option<RepositoryId>> {
        let Some(name) = self.repository.clone() else {
            return Ok(None);
        };
        let selector = crate::repository::named_in(name, self.directory.as_deref())?;
        let repositories = crate::client::repositories::list(paths).await?;
        let repository =
            crate::repository::select(&repositories, selector, &crate::cli::checkouts::origins())
                .await?;
        Ok(Some(repository.id.clone()))
    }

    /// The space among `spaces` the command acts on, `typed` first, as
    /// [`acted_on`] finds it for this process.
    pub(super) fn acting_space<'a>(
        &self,
        typed: Option<&SpaceSelector>,
        spaces: &'a Spaces,
    ) -> Option<&'a Space> {
        let workspaces = spaces.clone().into_workspaces();
        let context = WorkspaceContext::from_directory(&workspaces, self.directory.as_deref());
        let scoped = crate::env::inherited_scope(&self.env).is_some();
        let own_first = match (self.converting && scoped, self.triggering) {
            (true, _) => OwnFirst::Space,
            (false, true) => OwnFirst::Chat,
            (false, false) => OwnFirst::Never,
        };
        let own_chat = crate::env::own_space_without_worktree(&self.env);
        let scoping = self.workspace_scoping();
        acted_on(typed, own_chat, own_first, scoping, spaces, &context)
    }

    /// The explicitly typed workspace, else the one containing the current
    /// directory, else the scoped execution's own workspace.
    fn workspace<'a>(&self, workspaces: &'a [Workspace]) -> Option<&'a Workspace> {
        WorkspaceContext::from_directory(workspaces, self.directory.as_deref()).resolve(
            self.workspace.as_ref(),
            self.workspace_scoping(),
            ScopeOrder::AfterDirectory,
        )
    }
}

/// Which of the caller's own spaces a command takes before the current one
/// when it names none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OwnFirst {
    Never,
    /// Its chat, as the trigger commands do.
    Chat,
    /// Its chat or workspace, as a scoped caller's conversion does.
    Space,
}

/// The space among `spaces` a command acts on: `typed`, else the caller's
/// own space that `own_first` names, else the current space.
pub(super) fn acted_on<'a>(
    typed: Option<&SpaceSelector>,
    own_chat: Option<SpaceId>,
    own_first: OwnFirst,
    scoping: Scoping,
    spaces: &'a Spaces,
    context: &WorkspaceContext,
) -> Option<&'a Space> {
    let find =
        |own: SpaceSelector| (spaces.iter()).find(|space| own.selects(&space.id, space.number));
    match (own_first, typed, &own_chat) {
        (OwnFirst::Space, _, _) => return find(own_space(typed, own_chat, scoping, context)?),
        (OwnFirst::Chat, None, Some(chat)) => return find(SpaceSelector::Id(chat.clone())),
        _ => {}
    }
    let here = context.resolve(None, scoping, ScopeOrder::AfterDirectory);
    current_space(typed, own_chat, spaces, here)
}

/// The space a command acts on when it names none, as
/// `Fallback::CurrentDirectory` resolves it: `typed`, else in the caller's
/// own chat the workspace `here` when it is below the chat, else the chat,
/// and outside a chat the workspace `here`.
pub(super) fn current_space<'a>(
    typed: Option<&SpaceSelector>,
    own_chat: Option<SpaceId>,
    spaces: &'a Spaces,
    here: Option<&Workspace>,
) -> Option<&'a Space> {
    if let Some(selector) = typed {
        return (spaces.iter()).find(|space| selector.selects(&space.id, space.number));
    }
    let id = match own_chat {
        // A chat in a workspace's worktree acts on itself, not on its host.
        Some(chat) => {
            let below = spaces.below(&chat);
            let here = here.filter(|workspace| below.iter().any(|space| space.id == workspace.id));
            here.map_or(chat, |workspace| workspace.id.clone())
        }
        None => here?.id.clone(),
    };
    (spaces.iter()).find(|space| space.id == id)
}

/// The repository a launch goes in, where the command decides it: the one
/// it names, else that of the first of the spaces `launch` names that has
/// one, such as `--in`'s workspace, `--parent`'s space or `--copy`'s
/// workspace. None leaves it to the current space or checkout. A space
/// `spaces` lacks leaves it unknown.
pub(super) fn launch_repository(
    named: Option<RepositoryId>,
    launch: [Option<&SpaceSelector>; 3],
    spaces: &Spaces,
) -> Result<Option<RepositoryId>> {
    if named.is_some() {
        return Ok(named);
    }
    for selector in launch.into_iter().flatten() {
        // Space 0, the top level, has no repository.
        if selector.selects(&SpaceId::root(), SpaceNumber::new(0)) {
            continue;
        }
        let space = (spaces.iter())
            .find(|space| selector.selects(&space.id, space.number))
            .with_context(|| format!("no space {selector} is listed"))?;
        if let Some(repository) = space.repository_id() {
            return Ok(Some(repository.clone()));
        }
    }
    Ok(None)
}

/// Whether `--issue` offers the issues a space of the repository `own`
/// links: they are that repository's, so not when the command names
/// another.
pub(super) fn offers_own_issues(own: Option<&RepositoryId>, named: Option<&RepositoryId>) -> bool {
    named.is_none() || named == own
}

/// The space whose attached files a command reads: `typed` as given,
/// since a removed space keeps its files though no listing has it, else
/// the space it acts on.
pub(super) fn files_space(
    typed: Option<&SpaceSelector>,
    acting: Option<&Space>,
) -> Option<SpaceSelector> {
    typed
        .cloned()
        .or_else(|| acting.map(|space| SpaceSelector::id(&space.id)))
}

/// The space a command acts on that falls back to the caller's own, as a
/// bare edit number or a scoped caller's conversion does: `typed`, else
/// the caller's own chat or workspace, else the workspace `context` finds
/// the current directory in; none leaves the daemon to take the caller's
/// own.
pub(super) fn own_space(
    typed: Option<&SpaceSelector>,
    own_chat: Option<SpaceId>,
    scoping: Scoping,
    context: &WorkspaceContext,
) -> Option<SpaceSelector> {
    if let Some(typed) = typed {
        return Some(typed.clone());
    }
    if let Some(chat) = own_chat {
        return Some(SpaceSelector::Id(chat));
    }
    let workspace = context.resolve(None, scoping, ScopeOrder::BeforeDirectory)?;
    Some(SpaceSelector::id(&workspace.id))
}

/// How long a completion's lookup waits before it offers nothing, so a slow
/// daemon never holds up the shell for long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LookupLimit(Duration);

impl Default for LookupLimit {
    fn default() -> Self {
        Self(Duration::from_millis(500))
    }
}

impl LookupLimit {
    /// The part of the limit a lookup that asks another machine may take,
    /// which leaves this machine's lookups the rest.
    pub(super) fn remote(self) -> Duration {
        self.0 / 2
    }

    /// The limit `variable`, the environment's value of
    /// [`crate::env::TEST_COMPLETION_LIMIT_MS`], sets. Only a `debug` build heeds it.
    pub(super) fn of(variable: Option<&str>, debug: bool) -> Self {
        (variable.filter(|_| debug))
            .and_then(|millis| millis.parse().ok())
            .map_or_else(Self::default, |millis| Self(Duration::from_millis(millis)))
    }
}

pub(super) async fn live<T>(
    limit: LookupLimit,
    lookup: impl Future<Output = Result<T>>,
) -> Result<T> {
    tokio::time::timeout(limit.0, lookup)
        .await
        .context("live completion lookup timed out")?
}
