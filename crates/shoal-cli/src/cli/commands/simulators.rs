use crate::cli::args::resources::{AcquireSimArgs, HistorySimArgs, LeasesArgs};
use crate::cli::context::CommandContext;
use crate::cli::leaf::{Effect, LeafCommand};
use crate::cli::ui::Acting;
use crate::client::output::leases::SimulatorAcquired;
use anyhow::Result;
use shoal_ids::execution_ids::ExecutionId;

use super::acquisition::{Finish, obtain};
use crate::cli::{
    args::SpaceFilter,
    context::Context,
    output::{Palette, Style},
    ui,
};
use crate::client::leases;
use shoal_protocol::sim::{AuditEntry, SimRequest, Simulator, SimulatorCatalog, SimulatorOverview};
use shoal_protocol::space_names::SpaceSelector;

pub(super) async fn fetch_catalog(
    ctx: &Context,
    workspace: &SpaceSelector,
) -> Result<SimulatorCatalog> {
    leases::simulator_catalog(&ctx.paths, workspace.clone()).await
}

pub(super) fn render_catalog(catalog: &SimulatorCatalog, palette: Palette) {
    let policy = &catalog.policy;
    outln!(
        "Capacity: {} booted, {} devices; idle devices deleted after {} seconds",
        policy.max_booted,
        policy.max_devices,
        policy.idle_seconds
    );
    if policy.allow_any {
        outln!("Devices outside the profiles: allowed with a reason");
    }
    for (name, profile) in &policy.profiles {
        let preferred = if catalog.preferred.contains(name) {
            " (preferred)"
        } else if policy.default.as_deref() == Some(name) {
            " (default)"
        } else {
            ""
        };
        outln!(
            "{}: {} / {}{}",
            palette.paint(Style::Heading, name),
            profile.device,
            if profile.runtime.is_empty() {
                "latest iOS"
            } else {
                &profile.runtime
            },
            preferred
        );
    }
    if policy.profiles.is_empty() {
        outln!("No configured profiles");
    }
    if let Some(error) = &catalog.inventory_error {
        outln!(
            "{}",
            palette.paint(
                Style::Warning,
                format!("Installed device types and runtimes unavailable: {error}")
            )
        );
        return;
    }
    outln!("{}", palette.paint(Style::Heading, "Runtimes"));
    for runtime in &catalog.runtimes {
        outln!("  {}  {}", runtime.name, runtime.identifier);
    }
    outln!("{}", palette.paint(Style::Heading, "Device types"));
    for device in &catalog.device_types {
        outln!("  {}  {}", device.name, device.identifier);
    }
}

pub(super) async fn history(
    ctx: &CommandContext<HistorySimArgs>,
    filter: SpaceFilter,
    limit: u32,
    before: Option<i64>,
) -> Result<i32> {
    let workspace = ui::select_workspace_filter(ctx, filter, &listing()).await?;
    let entries = leases::simulator_history(&ctx.paths, workspace.clone(), limit, before).await?;
    ctx.show(entries, |entries| {
        for entry in entries {
            for line in history_lines(entry) {
                outln!("{line}");
            }
        }
        if entries.is_empty() {
            outln!("No clean-device requests");
        }
    })?;
    Ok(0)
}

/// Exit 2 means the simulator is busy or awaiting approval. A queued request
/// returns only once acquired or denied.
impl LeafCommand for AcquireSimArgs {
    const PATH: &'static [&'static str] = &["acquire", "sim"];
    const EFFECT: Effect = Effect::Action;
    type Output = SimulatorAcquired;
}

impl LeafCommand for HistorySimArgs {
    const PATH: &'static [&'static str] = &["history", "sim"];
    const EFFECT: Effect = Effect::Read;
    type Output = Vec<shoal_protocol::sim::AuditEntry>;
}

pub(super) async fn acquire(
    ctx: &CommandContext<AcquireSimArgs>,
    workspace: SpaceSelector,
    request: SimRequest,
) -> Result<i32> {
    let outcome = obtain(ctx, "a simulator", request.queue, async || {
        leases::acquire_simulator(workspace.clone(), request.clone())
            .send(&ctx.paths)
            .await
    })
    .await?;
    outcome.finish(
        ctx,
        |sim| ctx.emit_styled(Style::Success, &describe(&sim), sim),
        std::convert::identity,
    )
}

pub(super) async fn overview(ctx: &CommandContext<LeasesArgs>, filter: SpaceFilter) -> Result<i32> {
    if ctx.paths.listing_machine().is_some() {
        return super::workspace_overviews(
            ctx,
            async |workspace| {
                leases::simulators(Some(SpaceSelector::id(&workspace.id)))
                    .send(&ctx.paths)
                    .await
            },
            render_overview,
        )
        .await;
    }
    let workspace = ui::select_workspace_filter(ctx, filter, &listing()).await?;
    let overview = leases::simulators(workspace.clone())
        .send(&ctx.paths)
        .await?;
    ctx.show_leases(overview, |overview| {
        render_overview(overview, Palette::stdout(ctx.json))
    })?;
    Ok(0)
}

pub(super) fn render_overview(overview: &SimulatorOverview, palette: Palette) {
    for sim in &overview.simulators {
        // An idle device has no lease, so no one acquired it.
        let acquirer = match sim.lease_name {
            Some(_) => format!("  acquired by {}", sim.acquirer.kind()),
            None => String::new(),
        };
        outln!(
            "{}  {}  {}  {}  {}{acquirer}",
            sim.udid.as_deref().unwrap_or("pending"),
            sim.lease_name.as_deref().unwrap_or("idle"),
            palette.simulator_state(sim.state),
            sim.device,
            sim.runtime
        );
    }
    if overview.simulators.is_empty() {
        outln!("No managed simulators");
    }
}

fn describe(sim: &Simulator) -> String {
    format!(
        "{}={} ({}, {})",
        sim.lease_name.as_deref().unwrap_or("default"),
        sim.udid.as_deref().unwrap_or("pending"),
        sim.device,
        sim.runtime
    )
}

/// A request for a clean simulator, on lines of its own.
pub(super) fn history_lines(entry: &AuditEntry) -> Vec<String> {
    let request = &entry.request;
    let action = (request.action).map_or_else(|| "none".into(), |action| action.to_string());
    let erased =
        (request.apps_removed).map_or_else(|| "unknown/not erased".into(), |apps| apps.to_string());
    let actor = (request.execution_id.as_ref()).map_or("unscoped caller", ExecutionId::as_str);
    let reason = request.request.reason.as_deref().unwrap_or("MISSING");
    let mut lines = vec![
        format!(
            "#{} at {}  {}/{}  {}  action={action}  erased-apps={erased}  actor={actor}",
            entry.id,
            request.requested_at,
            request.workspace_name,
            request.request.name,
            request.status,
        ),
        format!("  reason: {reason}"),
    ];
    lines.extend(request.error.iter().map(|error| format!("  {error}")));
    lines.extend(request.evicted.iter().map(|evicted| {
        let apps =
            (evicted.installed_apps).map_or_else(|| "unknown".into(), |apps| apps.to_string());
        let device = evicted.udid.as_deref().unwrap_or(&evicted.id);
        format!("  eviction planned: {device} ({apps} apps)")
    }));
    lines
}

pub(super) fn listing() -> Acting {
    Acting::request(|space| crate::client::leases::simulators(Some(space)))
}
