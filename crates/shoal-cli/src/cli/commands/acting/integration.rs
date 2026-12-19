use crate::cli::{
    args::integration::{IntegrationCommand, ShellCommand},
    ui::Acting,
};

pub(super) fn acting(command: &IntegrationCommand) -> Option<Acting> {
    match command {
        IntegrationCommand::Skill { .. }
        | IntegrationCommand::Python { .. }
        | IntegrationCommand::Lua { .. }
        | IntegrationCommand::Rpc(_)
        | IntegrationCommand::Shell {
            command: ShellCommand::Completions(_) | ShellCommand::Init(_) | ShellCommand::Recover(_),
        } => None,
    }
}
