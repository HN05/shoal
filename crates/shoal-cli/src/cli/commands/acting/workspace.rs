use crate::cli::{
    args::workspace::{SetupArgs, WorkspaceCommand},
    commands::{cd, edit, refresh, restore, setup, worktree_rm},
    ui::Acting,
};

pub(super) fn acting(command: &WorkspaceCommand) -> Option<Acting> {
    Some(match command {
        WorkspaceCommand::Cd(_) => cd::entering(),
        WorkspaceCommand::Edit(_) => edit::editing(),
        WorkspaceCommand::Setup(SetupArgs { skip, .. }) => setup::setting_up(*skip),
        WorkspaceCommand::Refresh(_) => refresh::refreshing(),
        WorkspaceCommand::Checkpoint(_) => restore::taking(),
        WorkspaceCommand::Worktree { .. } => worktree_rm::removing(),
        // An adoption names a directory, not a space.
        WorkspaceCommand::Adopt(_) => return None,
    })
}
