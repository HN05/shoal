use crate::cli::{
    args::workspace::{SetupArgs, WorkspaceCommand},
    commands::{cd, edit, refresh, restore, setup},
    ui::Acting,
};

pub(super) fn acting(command: &WorkspaceCommand) -> Option<Acting> {
    Some(match command {
        WorkspaceCommand::Cd(_) | WorkspaceCommand::Home(_) => cd::entering(),
        WorkspaceCommand::Edit(_) => edit::editing(),
        WorkspaceCommand::Setup(SetupArgs { skip, .. }) => setup::setting_up(*skip),
        WorkspaceCommand::Refresh(_) => refresh::refreshing(),
        WorkspaceCommand::Checkpoint(_) => restore::taking(),
        // An adoption names a directory, and a worktree command a worktree,
        // not a space.
        WorkspaceCommand::Adopt(_) | WorkspaceCommand::Worktree { .. } => return None,
    })
}
