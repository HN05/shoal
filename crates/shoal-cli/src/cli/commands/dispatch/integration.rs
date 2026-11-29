use anyhow::Result;

use crate::cli::{
    args::integration::{IntegrationCommand, ShellCommand},
    commands::skill,
    context::Context,
    shell,
};

pub(in crate::cli::commands) async fn run(
    ctx: Context,
    command: IntegrationCommand,
) -> Result<i32> {
    match command {
        IntegrationCommand::Skill { command } => {
            skill::run(command.as_ref(), ctx.json, Some(ctx.paths.state.clone()))
        }
        // The shell sources these scripts, so they print as text in every
        // format: an agent's shell inherits `SHOAL_OUTPUT=json`.
        IntegrationCommand::Shell {
            command: ShellCommand::Completions { shell },
        } => {
            outln!("{}", shell::completions(shell)?);
            Ok(0)
        }
        IntegrationCommand::Shell {
            command: ShellCommand::Init,
        } => {
            outln!("{}", shell::INIT);
            Ok(0)
        }
        IntegrationCommand::Shell {
            command: ShellCommand::Recover { .. },
        } => unreachable!("shell recovery is handled before loading paths"),
    }
}
