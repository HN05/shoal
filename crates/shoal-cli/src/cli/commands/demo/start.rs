//! `shoal demo start`.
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
use shoal_protocol::demos::{Overrides, Start};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for DemoStartArgs {
    const PATH: &'static [&'static str] = &["demo", "start"];
    type Output = DemoStart;
}

pub(super) async fn start(
    ctx: &CommandContext<DemoStartArgs>,
    workspace: Option<SpaceSelector>,
    name: Option<String>,
    overrides: Overrides,
    queue: bool,
    command: Vec<OsString>,
) -> Result<i32> {
    // Before a picker opens; the daemon checks them again.
    overrides.validate()?;
    let command = arguments(command)?;
    let id = ui::select_workspace(ctx, workspace, Fallback::CurrentDirectory(&starting())).await?;
    let workspace = crate::client::workspaces::inspect(id)
        .send(&ctx.paths)
        .await?
        .workspace;
    let start = Start {
        name,
        command,
        overrides,
        queue,
        launch: uuid::Uuid::new_v4().to_string(),
        env: Some(crate::terminal::start_environment()),
    };
    let starting = demos::start(&ctx.paths, SpaceSelector::id(&workspace.id), start);
    let started = ctx.progress("Starting the demo", starting).await?;
    started.finish(
        ctx,
        |running| {
            let name = &running.launch.name;
            let opening = format!("shoal demo {name} --workspace {}", workspace.number);
            ctx.emit_styled(
                Style::Success,
                &format!("Started demo {name}; open it with {opening}"),
                *running,
            )
        },
        std::convert::identity,
    )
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
