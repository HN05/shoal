//! `shoal demo start`.
use crate::cli::args::space_arg::ItemSpace;
use crate::cli::args::space_arg::SpaceArg;
use shoal_selectors::Selector;
use std::ffi::OsString;

use anyhow::{Result, anyhow};

use crate::{
    cli::{
        args::sessions::DemoStartArgs,
        commands::acquisition::Finish as _,
        context::CommandContext,
        leaf::LeafCommand,
        output::Style,
        ui::{self, Acting, Fallback},
    },
    client::{demos, output::demo::DemoStart},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::{Overrides, Start};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for DemoStartArgs {
    const PATH: &'static [&'static str] = &["demo", "start"];
    type Output = DemoStart;
}

pub(super) async fn start(
    ctx: &CommandContext<DemoStartArgs>,
    workspace: Option<SpaceArg>,
    name: Option<String>,
    overrides: Overrides,
    queue: bool,
    command: Vec<OsString>,
    launch: Option<String>,
) -> Result<i32> {
    // Before a picker opens; the daemon checks them again.
    overrides.validate()?;
    let command = arguments(command)?;
    let workspace = ui::maybe_space_of(ctx, workspace).await?;
    let id = ui::select_workspace(ctx, workspace, Fallback::CurrentDirectory(&starting())).await?;
    let workspace = crate::client::workspaces::inspect(id)
        .send(&ctx.paths)
        .await?
        .workspace;
    let launch = launch.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let (resumed, resumed_launch) = (workspace.id.clone(), launch.clone());
    crate::installed::resume_with(move || {
        let arguments = crate::installed::arguments::arguments();
        resume_arguments(arguments, &resumed, &resumed_launch)
    });
    let start = Start {
        name,
        command,
        overrides,
        queue,
        launch,
        env: Some(crate::terminal::start_environment(&ctx.env)),
    };
    let starting = demos::start(&ctx.paths, SpaceSelector::id(&workspace.id), start);
    let started = ctx.progress("Starting the demo", starting).await?;
    started.finish(
        ctx,
        |running| {
            let name = &running.launch.name;
            let opening = format!(
                "shoal demo {name} --workspace {}",
                Selector::from(workspace.number)
            );
            ctx.emit_styled(
                Style::Success,
                &format!("Started demo {name}; open it with {opening}"),
                *running,
            )
        },
        std::convert::identity,
    )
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

/// The demo's command, which the daemon receives as text.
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
