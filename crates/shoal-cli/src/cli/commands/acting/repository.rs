use crate::cli::{
    args::repository::{ForgeCommand, LabelCommand, RepoCommand, RepositoryCommand},
    ui::Acting,
};

pub(super) fn acting(command: &RepositoryCommand) -> Option<Acting> {
    match command {
        RepositoryCommand::Repo {
            command:
                None
                | Some(
                    RepoCommand::Sync(_)
                    | RepoCommand::Config(_)
                    | RepoCommand::Add(_)
                    | RepoCommand::Rename(_)
                    | RepoCommand::Share(_)
                    | RepoCommand::Unshare(_)
                    | RepoCommand::Rm(_)
                    | RepoCommand::Move(_)
                    | RepoCommand::Ls(_),
                ),
            ..
        }
        | RepositoryCommand::Forge {
            command:
                ForgeCommand::Capabilities(_)
                | ForgeCommand::Reactions(_)
                | ForgeCommand::Api(_)
                | ForgeCommand::Download(_),
        }
        | RepositoryCommand::Label {
            command:
                LabelCommand::Ls(_)
                | LabelCommand::Create(_)
                | LabelCommand::Edit(_)
                | LabelCommand::Delete(_),
        } => None,
    }
}
