use crate::cli::args::space_arg::ItemSpace;
use shoal_selectors::Selector;
use std::ffi::OsString;

use anyhow::{Result, anyhow};

use super::open;
use crate::{
    cli::{
        args::sessions::DemoStartArgs,
        commands::acquisition::Finish as _,
        context::CommandContext,
        leaf::{Effect, LeafCommand},
        output::Style,
        ui::{self, Acting, Fallback},
    },
    client::{demos, output::demo::DemoStart},
    model::Workspace,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::{Overrides, Running, Start};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for DemoStartArgs {
    const PATH: &'static [&'static str] = &["demo", "start"];
    const EFFECT: Effect = Effect::Action;
    type Output = DemoStart;
}

pub(super) async fn start(ctx: &CommandContext<DemoStartArgs>, args: DemoStartArgs) -> Result<i32> {
    let overrides = Overrides {
        preset: args.preset,
        scheme: args.scheme,
        opener: args.opener,
        ports: args.ports,
    };
    // Before a picker opens; the daemon checks them again.
    overrides.validate()?;
    let command = arguments(args.command)?;
    let workspace = ui::maybe_space_of(ctx, args.by_item.or(args.workspace)?).await?;
    let id = ui::select_workspace(ctx, workspace, Fallback::Picker(&starting())).await?;
    let workspace = crate::client::workspaces::inspect(id)
        .send(&ctx.paths)
        .await?
        .workspace;
    let launch = args
        .launch
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let (resumed, resumed_launch) = (workspace.id.clone(), launch.clone());
    crate::installed::resume_with(move || {
        let arguments = crate::installed::arguments::arguments();
        resume_arguments(arguments, &resumed, &resumed_launch)
    });
    let start = Start {
        name: args.name,
        command,
        overrides,
        queue: args.queue,
        launch,
        env: Some(crate::terminal::start_environment(&ctx.env)),
    };
    let starting = demos::start(&ctx.paths, SpaceSelector::id(&workspace.id), start);
    let started = ctx.progress("Starting the demo", starting).await?;
    let mut started_name = None;
    let code = started.finish(
        ctx,
        |running| {
            started_name = Some(running.launch.name.clone());
            announce(ctx, &workspace, *running)
        },
        std::convert::identity,
    )?;
    match started_name {
        Some(name) if args.open => open::open_started(ctx, &workspace, &name).await,
        _ => Ok(code),
    }
}

fn announce(
    ctx: &CommandContext<DemoStartArgs>,
    workspace: &Workspace,
    running: Running,
) -> Result<()> {
    let name = &running.launch.name;
    let opening = format!(
        "shoal demo open {name} --workspace {}",
        Selector::from(workspace.number)
    );
    let message = format!("Started demo {name}; open it with {opening}");
    ctx.emit_styled(Style::Success, &message, running)
}

/// `arguments`, the start's own, naming the workspace `workspace` it chose
/// and its launch `launch`, so the release an update installs sends the same
/// start again; both go before the demo's command, which follows `--`.
fn resume_arguments(
    mut arguments: Vec<OsString>,
    workspace: &SpaceId,
    launch: &str,
) -> Vec<OsString> {
    use crate::installed::arguments::without_option;
    // The demo's command keeps every argument as given.
    let end = (arguments.iter().position(|argument| argument == "--")).unwrap_or(arguments.len());
    let command = arguments.split_off(end);
    let kept = without_option(without_option(arguments, "--workspace"), "-w");
    let kept = (ItemSpace::FLAGS.iter()).fold(kept, |kept, flag| without_option(kept, flag));
    let kept = without_option(kept, "--launch");
    let named = vec![
        "--workspace".into(),
        workspace.as_str().into(),
        "--launch".into(),
        launch.into(),
    ];
    [kept, named, command].concat()
}

fn arguments(command: Vec<OsString>) -> Result<Vec<String>> {
    (command.into_iter())
        .map(|arg| {
            arg.into_string()
                .map_err(|arg| anyhow!("the demo's command is not UTF-8: {}", arg.display()))
        })
        .collect()
}

pub(super) fn starting() -> Acting {
    Acting::here(crate::client::executions::command_run)
}

#[cfg(test)]
mod tests;
