use anyhow::Result;

use crate::cli::{
    args::integration::{
        IntegrationCommand, LuaCommand, PythonCommand, RpcArgs, ShellCommand, ShellCompletionsArgs,
        ShellInitArgs, ShellRecoverArgs, SkillCommand,
    },
    commands::{lua, python, rpc, skill},
    context::Context,
    leaf::{Effect, LeafCommand},
    shell,
};
use crate::client::output::Text;

// The shell sources these scripts, so they print as text in every format:
// an agent's shell inherits `SHOAL_OUTPUT=json`.
impl LeafCommand for ShellCompletionsArgs {
    const PATH: &'static [&'static str] = &["shell", "completions"];
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

impl LeafCommand for ShellInitArgs {
    const PATH: &'static [&'static str] = &["shell", "init"];
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

impl LeafCommand for ShellRecoverArgs {
    const PATH: &'static [&'static str] = &["shell", "recover"];
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

pub(in crate::cli::commands) async fn run(
    ctx: Context,
    command: IntegrationCommand,
) -> Result<i32> {
    match command {
        IntegrationCommand::Skill { command: None, .. } => skill::run(ctx.json),
        IntegrationCommand::Skill {
            command: Some(SkillCommand::Ls(args)),
            ..
        } => skill::list(&ctx.typed(&args), args).await,
        IntegrationCommand::Skill {
            command: Some(SkillCommand::Add(args)),
            ..
        } => skill::add(&ctx.typed(&args), args).await,
        IntegrationCommand::Skill {
            command: Some(SkillCommand::Rm(args)),
            ..
        } => skill::remove(&ctx.typed(&args), args).await,
        IntegrationCommand::Shell {
            command: ShellCommand::Completions(args),
        } => {
            outln!("{}", shell::completions(args.shell)?);
            Ok(0)
        }
        IntegrationCommand::Shell {
            command: ShellCommand::Init(_),
        } => {
            out!(
                "{}",
                shell::init_script(ctx.inherits_scope(), &ctx.paths.state)
            );
            Ok(0)
        }
        IntegrationCommand::Shell {
            command: ShellCommand::Recover(_),
        } => unreachable!("shell recovery is handled before loading paths"),
        IntegrationCommand::Python {
            command: PythonCommand::Path(args),
        } => python::path(&ctx.typed(&args)),
        IntegrationCommand::Lua {
            command: LuaCommand::Path(args),
        } => lua::path(&ctx.typed(&args)),
        IntegrationCommand::Rpc(RpcArgs { schema: true }) => rpc::schema(),
        IntegrationCommand::Rpc(args) => rpc::serve(&ctx.typed(&args)).await,
    }
}
