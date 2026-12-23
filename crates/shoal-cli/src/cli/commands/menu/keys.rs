use crate::cli::args::changes::DiffArgs;
use anyhow::{Context as _, Result, ensure};
use shoal_protocol::reach::Question;

use super::{Choice, View, execute::execute_command, rows::Row};
use crate::cli::commands::{approvals, service};
use crate::cli::{
    Command,
    args::{
        ConfirmationArgs, SpaceTargetArgs,
        changes::ChangesCommand,
        create::{CreateCommand, StartArgs},
        items::{ItemArgs, ItemWord, ItemsCommand, ViewArgs},
        lifecycle::{LifecycleCommand, RmArgs, StopArgs},
        repository::{RepoCommand, RepoMenuArgs, RepoSyncArgs, RepositoryCommand},
        sessions::{AttachArgs, DemoCommand, DemoHelpArgs, DemoOpenArgs, SessionsCommand},
        space::{SpaceCommand, StatusArgs},
        space_arg::{ItemSpace, SpaceArg},
        workspace::{CdArgs, CdTarget, WorkspaceCommand, WorktreeAddArgs, WorktreeCommand},
    },
    context::Context,
    ui::Key,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Enter,
    Delete,
    Execute,
    Add,
    Status,
    Stop,
    Attach,
    Diff,
    View,
}

impl Action {
    /// Every action, in the order headers list them: by how often each is used.
    pub(super) const ALL: [Self; 9] = [
        Self::Enter,
        Self::Attach,
        Self::Diff,
        Self::View,
        Self::Add,
        Self::Execute,
        Self::Status,
        Self::Stop,
        Self::Delete,
    ];

    pub(super) fn key(self) -> Key {
        match self {
            Self::Enter => Key::Enter,
            Self::Delete => Key::Ctrl('d'),
            Self::Execute => Key::Ctrl('e'),
            Self::Add => Key::Ctrl('a'),
            Self::Status => Key::Ctrl('o'),
            Self::Stop => Key::Ctrl('s'),
            Self::Attach => Key::Ctrl('t'),
            Self::Diff => Key::Ctrl('f'),
            Self::View => Key::Ctrl('v'),
        }
    }

    pub(super) fn of(key: Key) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|action| action.key() == key)
            .context("unknown picker action")
    }

    /// What it does, for the header; Enter's depends on the view.
    pub(super) fn label(self, view: View) -> &'static str {
        match self {
            Self::Enter => view.enter_label(),
            Self::Delete => "delete",
            Self::Execute => "execute",
            Self::Add => "add",
            Self::Status => "status",
            Self::Stop => "stop",
            Self::Attach => "attach",
            Self::Diff => "diff",
            Self::View => "view",
        }
    }

    /// Workspace processes cannot add, delete, stop or attach.
    pub(super) fn allowed_scoped(self) -> bool {
        matches!(
            self,
            Self::Enter | Self::Execute | Self::Status | Self::Diff | Self::View
        )
    }
}

/// Add adds wherever it is pressed; Enter does what the row asks for, and
/// other keys act on the row's workspace.
pub(super) async fn command(ctx: &Context, action: Action, row: Row) -> Result<Choice> {
    if action == Action::Add {
        return Ok(Choice::Run(Box::new(add())));
    }
    if action == Action::Enter {
        return enter(ctx, row).await;
    }
    let space = row.space();
    ensure!(space.is_some(), "select a space for this action");
    if let Some(chat) = chat_id(ctx, space.as_ref()).await? {
        return Ok(Choice::Run(Box::new(chat_action(
            action,
            SpaceSelector::Id(chat),
        )?)));
    }
    Ok(Choice::Run(Box::new(
        workspace_command(ctx, action, space).await?,
    )))
}

/// The ID of the chat `space` names, if it is one, whose inbox rows only
/// some keys act on.
async fn chat_id(ctx: &Context, space: Option<&SpaceSelector>) -> Result<Option<SpaceId>> {
    let Some(space) = space else {
        return Ok(None);
    };
    Ok(
        match crate::client::spaces::present_space(&ctx.paths, space, Question::Read)
            .await?
            .map(crate::model::Space::into_workspace)
        {
            Some(Err(chat)) => Some(chat.id),
            _ => None,
        },
    )
}

/// Picks one of the items `space` links to view.
fn pick_item(space: Option<SpaceSelector>) -> Command {
    view(None, space, true)
}

fn view(item: Option<ItemWord>, space: Option<SpaceSelector>, pick: bool) -> Command {
    Command::Items(ItemsCommand::View(ViewArgs {
        items: ItemArgs {
            item,
            space: space.map(SpaceArg::from),
        },
        repo: Default::default(),
        no_comments: false,
        check: None,
        job: None,
        schema: false,
        web: false,
        layout: Default::default(),
        pick,
        live: false,
        limit: None,
        after: None,
        more: Vec::new(),
    }))
}

/// What `action` does to the chat `chat`: only attaching, viewing its items,
/// stopping and removing it act on a chat.
fn chat_action(action: Action, chat: SpaceSelector) -> Result<Command> {
    let chat = Some(chat);
    Ok(match action {
        Action::View => pick_item(chat),
        Action::Delete => Command::Lifecycle(LifecycleCommand::Rm(RmArgs {
            space: chat.into_iter().map(SpaceArg::from).collect(),
            by_item: ItemSpace::default(),
            confirmation: ConfirmationArgs::default(),
            wait: false,
        })),
        Action::Attach => Command::Sessions(SessionsCommand::Attach(AttachArgs {
            target: chat.map(SpaceArg::from),
            by_item: ItemSpace::default(),
            session: None,
            resume: None,
        })),
        Action::Stop => stop(chat),
        _ => anyhow::bail!("this action acts only on workspaces"),
    })
}

async fn enter(ctx: &Context, row: Row) -> Result<Choice> {
    Ok(Choice::Run(Box::new(match row {
        Row::Thread { number, .. } => {
            let thread = shoal_protocol::threads::ThreadNumber::Full(number);
            let ctx = ctx.reporting().typed(&super::Menu);
            let viewed = crate::cli::commands::threads::view(&ctx, thread).await?;
            return Ok(Choice::Done(viewed));
        }
        Row::Approval {
            number, created_at, ..
        } => {
            let ctx = ctx.reporting().typed(&super::Menu);
            let decided = approvals::decide_listed(&ctx, number, created_at).await?;
            return Ok(Choice::Done(decided));
        }
        Row::NeedsInput(space) | Row::Asleep(space) => {
            Command::Sessions(SessionsCommand::Attach(AttachArgs {
                target: Some(SpaceSelector::Id(space).into()),
                by_item: ItemSpace::default(),
                session: None,
                resume: None,
            }))
        }
        Row::Failed(space) | Row::Blocked(space) | Row::Elsewhere(space) => {
            Command::Space(SpaceCommand::Status(StatusArgs {
                space: Some(space.to_string()),
                item: None,
                page: Default::default(),
            }))
        }
        Row::Ready {
            space,
            url: Some(url),
        } => view(
            Some(ItemWord::from(url)),
            Some(SpaceSelector::Id(space)),
            false,
        ),
        Row::Ready { space, url: None } => {
            match chat_id(ctx, Some(&SpaceSelector::id(&space))).await? {
                // A chat marked itself, so its agent says what is ready.
                Some(chat) => Command::Sessions(SessionsCommand::Attach(AttachArgs {
                    target: Some(SpaceSelector::Id(chat).into()),
                    by_item: ItemSpace::default(),
                    session: None,
                    resume: None,
                })),
                None => Command::Space(SpaceCommand::Status(StatusArgs {
                    space: Some(space.to_string()),
                    item: None,
                    page: Default::default(),
                })),
            }
        }
        Row::Demo { workspace, name } => Command::Sessions(SessionsCommand::Demo {
            help: DemoHelpArgs {},
            command: Some(DemoCommand::Open(DemoOpenArgs {
                name: Some(name),
                workspace: Some(SpaceSelector::Id(workspace).into()),
                by_item: ItemSpace::default(),
            })),
        }),
        Row::Untracked(path) => Command::Workspace(WorkspaceCommand::Worktree {
            command: WorktreeCommand::Add(Box::new(WorktreeAddArgs {
                adopt: Some(path),
                ..WorktreeAddArgs::default()
            })),
        }),
        Row::Disk | Row::Cleanup => {
            let ctx = ctx.reporting().typed(&super::Menu);
            return Ok(Choice::Done(service::shoal_status(&ctx).await?));
        }
        Row::SyncFailed(repository) => Command::Repository(RepositoryCommand::Repo {
            menu: RepoMenuArgs {},
            command: Some(RepoCommand::Sync(RepoSyncArgs {
                repository: Some(repository.into()),
            })),
        }),
        Row::Workspace(workspace) => Command::Workspace(WorkspaceCommand::Cd(CdArgs {
            workspace: Some(CdTarget::Space(SpaceSelector::id(&workspace).into())),
            by_item: ItemSpace::default(),
        })),
        Row::Alert(id) => {
            ensure!(!id.is_empty(), "the notification names no workspace");
            Command::Workspace(WorkspaceCommand::Cd(CdArgs {
                workspace: Some(CdTarget::Space(SpaceSelector::Id(id.into()).into())),
                by_item: ItemSpace::default(),
            }))
        }
        Row::Add => add(),
    })))
}

fn stop(space: Option<SpaceSelector>) -> Command {
    Command::Lifecycle(LifecycleCommand::Stop(StopArgs {
        targets: SpaceTargetArgs {
            space: space.into_iter().map(SpaceArg::from).collect(),
            ..SpaceTargetArgs::default()
        },
        yes: false,
        skip_children: false,
        processes: false,
        leftovers: false,
    }))
}

fn add() -> Command {
    Command::Create(CreateCommand::Start(Box::new(StartArgs {
        mode: Some(crate::config::modes::ModeName::DEFAULT),
        ..Default::default()
    })))
}

async fn workspace_command(
    ctx: &Context,
    action: Action,
    workspace: Option<SpaceSelector>,
) -> Result<Command> {
    Ok(match action {
        Action::Enter => Command::Workspace(WorkspaceCommand::Cd(CdArgs {
            workspace: workspace.map(|workspace| CdTarget::Space(workspace.into())),
            by_item: ItemSpace::default(),
        })),
        Action::Delete => Command::Lifecycle(LifecycleCommand::Rm(RmArgs {
            space: workspace.into_iter().map(SpaceArg::from).collect(),
            by_item: ItemSpace::default(),
            confirmation: ConfirmationArgs::default(),
            wait: false,
        })),
        Action::Status => Command::Space(SpaceCommand::Status(StatusArgs {
            space: workspace.map(|workspace| workspace.to_string()),
            item: None,
            page: Default::default(),
        })),
        Action::Stop => stop(workspace),
        Action::Attach => Command::Sessions(SessionsCommand::Attach(AttachArgs {
            target: workspace.map(SpaceArg::from),
            by_item: ItemSpace::default(),
            session: None,
            resume: None,
        })),
        Action::Diff => Command::Changes(ChangesCommand::Diff(DiffArgs {
            target: workspace.map(|workspace| SpaceArg::from(workspace).into()),
            issue: None,
            thread: None,
            since: None,
        })),
        Action::View => pick_item(workspace),
        Action::Execute => execute_command(ctx, workspace).await?,
        Action::Add => add(),
    })
}

#[cfg(test)]
mod tests;
