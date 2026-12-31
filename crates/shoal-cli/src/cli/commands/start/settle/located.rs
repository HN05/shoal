use crate::cli::ui::Acting;
use std::ffi::OsString;

use anyhow::{Context as _, Result};
use shoal_protocol::launches::{ItemChoice, Launch};
use shoal_protocol::space_names::SpaceSelector;

use crate::cli::{args::create::StartArgs, commands::repositories, context::Context, ui};

/// The CLI fills in what only its process holds; the daemon settles the
/// spaces the arguments name or leave to it.
pub(super) async fn launch(ctx: &Context, args: &StartArgs) -> Result<Launch> {
    let pr = match &args.pr {
        Some(input) => Some(ItemChoice::from(ui::named_item(ctx, input.clone()).await?)),
        None => None,
    };
    let mut launch = args.launch(pr);
    launch.prompt = args.prompt.as_deref().map(read_prompt).transpose()?;
    launch.task = launch_args(args.args.clone())?;
    launch.path = (launch.path.take())
        .map(|path| repositories::absolute(ctx, path))
        .transpose()?;
    made_here(ctx, &mut launch)?;
    launch.env = Some(crate::terminal::start_environment(&ctx.env));
    launch.setup_env = Some(crate::env::without_secrets(&ctx.env));
    Ok(launch)
}

/// What only this process holds of where `launch` is made: its directory,
/// and the chat it runs in, which a new space goes below; a start in an
/// existing workspace creates none.
fn made_here(ctx: &Context, launch: &mut Launch) -> Result<()> {
    if launch.in_workspace.is_none() {
        launch.parent = (launch.parent.take())
            .or(crate::env::own_space_without_worktree(&ctx.env).map(SpaceSelector::Id));
    }
    launch.directory = ui::current_directory()?;
    Ok(())
}

fn read_prompt(text: &str) -> Result<String> {
    match text {
        "-" => std::io::read_to_string(std::io::stdin().lock())
            .context("read --prompt from standard input"),
        _ => Ok(text.to_owned()),
    }
}

fn launch_args(args: Vec<OsString>) -> Result<Vec<String>> {
    (args.into_iter())
        .map(|arg| {
            arg.into_string()
                .map_err(|arg| anyhow::anyhow!("agent argument {arg:?} is not UTF-8"))
        })
        .collect()
}

/// What the agent starts with decides nothing of which workspaces it reaches.
pub(in crate::cli::commands) fn starting() -> Acting {
    Acting::request(|space| {
        crate::client::launches::launch_request(shoal_protocol::launches::Launch {
            in_workspace: Some(Some(space).into()),
            ..Default::default()
        })
    })
}
