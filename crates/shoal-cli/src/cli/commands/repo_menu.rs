//! The bare `shoal repo` picker. A repository and key become an ordinary
//! [`Command`].
use anyhow::{Result, ensure};

use crate::cli::{
    Command,
    args::{
        ConfirmationArgs,
        create::{CreateCommand, StartArgs},
        repository::{
            RepoAddArgs, RepoCommand, RepoConfigArgs, RepoMenuArgs, RepoRenameArgs, RepoRmArgs,
            RepoSetupArgs, RepositoryCommand,
        },
    },
    context::Context,
    leaf::LeafCommand,
    ui::{self, Key, KeyBindings},
};
use crate::client::output::Text;
use shoal_protocol::launches::StartTarget;

/// The menu runs the command it picks, which prints its own output.
impl LeafCommand for RepoMenuArgs {
    const PATH: &'static [&'static str] = &["repo"];
    type Output = Text;
}

const REGISTER_ENTRY: &str = "register-repository";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RepoMenuAction {
    AddWorkspace,
    Register,
    Rename,
    Config,
    Setup,
    Delete,
}

const BINDINGS: &[(Key, &str, RepoMenuAction)] = &[
    (Key::Enter, "add workspace", RepoMenuAction::AddWorkspace),
    (Key::Ctrl('a'), "register", RepoMenuAction::Register),
    (Key::Ctrl('r'), "rename", RepoMenuAction::Rename),
    (Key::Ctrl('o'), "config", RepoMenuAction::Config),
    (Key::Ctrl('s'), "set up", RepoMenuAction::Setup),
    (Key::Ctrl('d'), "delete", RepoMenuAction::Delete),
];

pub(super) async fn choose(ctx: &Context) -> Result<Command> {
    let mut entries =
        ui::repository_choices(crate::client::repositories::list(&ctx.paths).await?).await;
    entries.push((REGISTER_ENTRY.into(), "+ Register repository".into()));
    let picked = ui::pick_with_keys(ctx, "Repository> ", entries, KeyBindings(BINDINGS))?;
    let action = resolve_action(picked.action, &picked.id)?;
    Ok(match action {
        RepoMenuAction::Register => repo(RepoCommand::Add(RepoAddArgs {
            source: ui::input(ctx, "Repository path or URL")?,
            name: None,
            path: None,
            shared: false,
        })),
        RepoMenuAction::AddWorkspace => {
            Command::Create(CreateCommand::Start(Box::new(StartArgs {
                repository: Some(StartTarget::Repository(picked.id)),
                mode: Some(crate::config::modes::ModeName::DEFAULT),
                ..Default::default()
            })))
        }
        RepoMenuAction::Rename => repo(RepoCommand::Rename(RepoRenameArgs {
            repository: Some(picked.id),
            name: Some(ui::input(ctx, "New name")?),
        })),
        RepoMenuAction::Config => repo(RepoCommand::Config(RepoConfigArgs {
            repository: Some(picked.id),
        })),
        RepoMenuAction::Setup => repo(RepoCommand::Setup(RepoSetupArgs {
            repository: Some(picked.id),
            here: false,
            agent: None,
            model: Default::default(),
            args: vec![],
        })),
        RepoMenuAction::Delete => repo(RepoCommand::Rm(RepoRmArgs {
            repository: Some(picked.id),
            machine: Vec::new(),
            all: false,
            force: false,
            confirmation: ConfirmationArgs::default(),
        })),
    })
}

/// Enter on the register entry registers; other actions need a repository.
fn resolve_action(action: RepoMenuAction, id: &str) -> Result<RepoMenuAction> {
    if id != REGISTER_ENTRY {
        return Ok(action);
    }
    ensure!(
        matches!(
            action,
            RepoMenuAction::AddWorkspace | RepoMenuAction::Register
        ),
        "select a repository for this action"
    );
    Ok(RepoMenuAction::Register)
}

fn repo(command: RepoCommand) -> Command {
    Command::Repository(RepositoryCommand::Repo {
        menu: RepoMenuArgs {},
        command: Some(command),
    })
}

#[cfg(test)]
mod tests;
