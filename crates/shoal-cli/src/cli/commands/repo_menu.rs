use anyhow::{Result, ensure};

use crate::cli::{
    Command,
    args::{
        ConfirmationArgs,
        create::{CreateCommand, StartArgs},
        repository::{
            RepoAddArgs, RepoCommand, RepoConfigArgs, RepoMenuArgs, RepoRenameArgs, RepoRmArgs,
            RepositoryCommand,
        },
    },
    context::Context,
    leaf::{Effect, LeafCommand},
    ui::{self, Key, KeyBindings},
};
use crate::client::output::Text;
use shoal_protocol::hub::MachineSelector;
use shoal_protocol::launches::StartTarget;

/// The menu runs the command it picks, which prints its own output.
impl LeafCommand for RepoMenuArgs {
    const PATH: &'static [&'static str] = &["repo"];
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

const REGISTER_ENTRY: &str = "register-repository";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RepoMenuAction {
    AddWorkspace,
    Register,
    Rename,
    Config,
    Configure,
    Delete,
}

const BINDINGS: &[(Key, &str, RepoMenuAction)] = &[
    (Key::Enter, "add workspace", RepoMenuAction::AddWorkspace),
    (Key::Ctrl('a'), "register", RepoMenuAction::Register),
    (Key::Ctrl('r'), "rename", RepoMenuAction::Rename),
    (Key::Ctrl('o'), "config", RepoMenuAction::Config),
    (Key::Ctrl('s'), "configure", RepoMenuAction::Configure),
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
        RepoMenuAction::Configure => configure(&picked.id),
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

/// A chat in the `configure` mode, told to configure the repository `id`.
/// It starts on this machine, which alone knows `id`.
fn configure(id: &str) -> Command {
    Command::Create(CreateCommand::Start(Box::new(StartArgs {
        mode: Some(crate::config::modes::ModeName::CONFIGURE),
        args: vec![format!("Configure the repository {id}.").into()],
        machine: Some(MachineSelector::This),
        ..Default::default()
    })))
}

fn repo(command: RepoCommand) -> Command {
    Command::Repository(RepositoryCommand::Repo {
        menu: RepoMenuArgs {},
        command: Some(command),
    })
}

#[cfg(test)]
mod tests;
