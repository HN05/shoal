use anyhow::Result;

use crate::cli::{
    args::integration::{
        IntegrationCommand, ShellCommand, ShellCompletionsArgs, ShellInitArgs, ShellRecoverArgs,
    },
    commands::skill,
    context::Context,
    leaf::LeafCommand,
    shell,
};
use crate::client::output::Text;

// The shell sources these scripts, so they print as text in every format:
// an agent's shell inherits `SHOAL_OUTPUT=json`.
impl LeafCommand for ShellCompletionsArgs {
    const PATH: &'static [&'static str] = &["shell", "completions"];
    type Output = Text;
}

impl LeafCommand for ShellInitArgs {
    const PATH: &'static [&'static str] = &["shell", "init"];
    type Output = Text;
}

impl LeafCommand for ShellRecoverArgs {
    const PATH: &'static [&'static str] = &["shell", "recover"];
    type Output = Text;
}

pub(in crate::cli::commands) async fn run(
    ctx: Context,
    command: IntegrationCommand,
) -> Result<i32> {
    match command {
        IntegrationCommand::Skill { command, .. } => {
            skill::run(command.as_ref(), ctx.json, Some(ctx.paths.state.clone()))
        }
        IntegrationCommand::Shell {
            command: ShellCommand::Completions(args),
        } => {
            outln!("{}", shell::completions(args.shell)?);
            Ok(0)
        }
        IntegrationCommand::Shell {
            command: ShellCommand::Init(_),
        } => {
            out!("{}", shell::init_script(&ctx.paths.state));
            Ok(0)
        }
        IntegrationCommand::Shell {
            command: ShellCommand::Recover(_),
        } => unreachable!("shell recovery is handled before loading paths"),
    }
}
