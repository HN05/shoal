use anyhow::{Context as _, Result, ensure};
use shoal_workers::hosting;

use super::{
    forward::forward,
    lookup::{find, running, scope},
    presets,
};
use crate::cli::{
    args::sessions::DemoOpenArgs,
    commands::viewer,
    context::{CommandContext, Context},
    leaf::{Effect, LeafCommand, Prints},
    output::Palette,
    ui,
};
use crate::client::output::demo::Forwarding;
use crate::model::Workspace;
use shoal_protocol::demos::{DemoUse, Kind, Running};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;

/// Opening a demo of another machine forwards it here; one of this machine
/// opens in its place.
impl LeafCommand for DemoOpenArgs {
    const PATH: &'static [&'static str] = &["demo", "open"];
    const EFFECT: Effect = Effect::Read;
    type Output = Forwarding;
}

pub(super) async fn open(
    ctx: &CommandContext<DemoOpenArgs>,
    name: Option<String>,
    workspace: Option<SpaceSelector>,
) -> Result<i32> {
    let selected = workspace.is_some();
    let workspace = scope(ctx, workspace).await?;
    let start_in = (workspace.as_ref())
        .filter(|_| selected)
        .map(|workspace| Selector::from(workspace.number));
    let demos = running(ctx, workspace.as_ref(), DemoUse::Operate).await?;
    let demo = match name {
        Some(name) => find(demos, &name, start_in)?,
        None => pick(ctx, demos)?,
    };
    open_demo(ctx, demo).await
}

/// Open the demo `name` that a start has just started in `workspace`, as
/// `shoal demo open` would.
pub(super) async fn open_started<C: Prints<Forwarding>>(
    ctx: &CommandContext<C>,
    workspace: &Workspace,
    name: &str,
) -> Result<i32> {
    let demos = running(ctx, Some(workspace), DemoUse::Operate).await?;
    let named = Selector::from(workspace.number);
    open_demo(ctx, find(demos, name, Some(named))?).await
}

async fn open_demo<C: Prints<Forwarding>>(ctx: &CommandContext<C>, demo: Running) -> Result<i32> {
    if let Some(machine) = demo.machine.clone() {
        return open_elsewhere(ctx, demo, &machine.name).await;
    }
    ensure!(ctx.on_terminal(), "opening a demo requires a terminal");
    open_running(ctx, &demo).await?;
    Ok(0)
}

async fn open_elsewhere<C: Prints<Forwarding>>(
    ctx: &CommandContext<C>,
    demo: Running,
    machine: &str,
) -> Result<i32> {
    match demo.kind {
        Kind::Terminal => show_elsewhere(ctx, demo, machine).await,
        Kind::Server | Kind::Web | Kind::Simulator => forward(ctx, demo, machine).await,
    }
}

async fn show_elsewhere(ctx: &Context, demo: Running, machine: &str) -> Result<i32> {
    ensure!(
        ctx.on_terminal(),
        "opening a terminal demo requires a terminal"
    );
    let followed = viewer::demo(&ctx.env, demo.workspace_id, demo.launch.name).await;
    Ok(viewer::view(ctx, followed, machine).await?.code)
}

pub(super) fn pick(ctx: &Context, demos: Vec<Running>) -> Result<Running> {
    ensure!(!demos.is_empty(), "no demos are running");
    let rows = ui::aligned(
        demos
            .iter()
            .map(|demo| {
                [
                    (demo.launch.name.clone(), None),
                    (demo.workspace.to_string(), None),
                ]
            })
            .collect(),
        Palette::picker(),
    );
    let choices: Vec<_> = demos
        .iter()
        .zip(&rows)
        .map(|(demo, row)| (demo, row.as_str()))
        .collect();
    ui::pick_choice(ctx, "Open demo> ", &choices).cloned()
}

async fn open_running(ctx: &Context, demo: &Running) -> Result<()> {
    match (&demo.launch.open, demo.launch.preset) {
        (Some(open), _) => run_opener(ctx, demo, open).await,
        (None, Some(preset)) => presets::open((&ctx.paths, &ctx.env), preset, demo).await,
        (None, None) => hosting::open_demo(&demo.launch, &ctx.env).await,
    }
}

async fn run_opener(ctx: &Context, demo: &Running, open: &[String]) -> Result<()> {
    let workspace =
        crate::client::workspaces::verify(&ctx.paths, SpaceSelector::id(&demo.workspace_id), false)
            .await?;
    let mut command = tokio::process::Command::new(&open[0]);
    shoal_core::env::hand_down(command.as_std_mut());
    command
        .args(&open[1..])
        .current_dir(&workspace.path)
        .envs(&demo.launch.environment);
    let status = crate::execution::run_in_terminal(command, &ctx.env)
        .await
        .with_context(|| format!("run the open command of demo {}", demo.launch.name))?;
    ensure!(
        status.success(),
        "the open command of demo {} exited with {status}",
        demo.launch.name
    );
    Ok(())
}
