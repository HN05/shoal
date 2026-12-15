use crate::cli::args::resources::{AcquirePortArgs, LeasesArgs};
use crate::cli::context::CommandContext;
use crate::cli::leaf::{Effect, LeafCommand};
use crate::cli::ui::Acting;
use crate::client::output::leases::PortAcquired;
use anyhow::{Result, ensure};

use crate::client::output::leases::Suggested;
use crate::{
    cli::{
        args::SpaceFilter,
        context::{Context, optional},
        output::{Palette, Style},
        ui,
    },
    client::leases::{self, PortAcquisition},
    model::{PortCatalog, PortOverview, PortRequest, PortReservation},
};
use shoal_protocol::space_names::SpaceSelector;

use super::workspace_overviews;

/// Exit 2 means nothing was reserved.
impl LeafCommand for AcquirePortArgs {
    const PATH: &'static [&'static str] = &["acquire", "port"];
    const EFFECT: Effect = Effect::Action;
    type Output = PortAcquired;
}

pub(super) async fn acquire(
    ctx: &CommandContext<AcquirePortArgs>,
    workspace: SpaceSelector,
    name: String,
    mut request: PortRequest,
) -> Result<i32> {
    loop {
        let acquired = (leases::acquire_port(workspace.clone(), name.clone(), request.clone()))
            .send(&ctx.paths)
            .await?;
        match acquired {
            PortAcquisition::Reserved(reservation) => {
                ctx.emit(
                    &describe(&reservation, Palette::stdout(ctx.json)),
                    reservation,
                )?;
                return Ok(0);
            }
            PortAcquisition::Approval(request) => return super::approvals::declined(ctx, &request),
            PortAcquisition::Suggested(proposal) => {
                if !ctx.interactive() {
                    let suggested = Suggested {
                        suggestion: proposal.clone(),
                        reserved: false,
                    };
                    ctx.emit_styled(
                        Style::Warning,
                        &format!(
                            "{}: port {} unavailable; suggested {}. Accept with --port {}",
                            proposal.name,
                            proposal.requested_port,
                            proposal.suggested_port,
                            proposal.suggested_port
                        ),
                        suggested,
                    )?;
                    return Ok(super::EXIT_BUSY);
                }
                outln!(
                    "{}: port {} {}; suggested {}",
                    proposal.name,
                    proposal.requested_port,
                    Palette::stdout(ctx.json).paint(Style::Warning, "unavailable"),
                    proposal.suggested_port
                );
                let accepted = ui::confirm(
                    ctx,
                    &format!("Acquire suggested port {}?", proposal.suggested_port),
                    &format!("--port {}", proposal.suggested_port),
                )?;
                if !accepted {
                    return Ok(super::EXIT_BUSY);
                }
                request = PortRequest {
                    port: Some(proposal.suggested_port),
                    env_var: Some(proposal.env_var),
                    reason: proposal.reason,
                    on_conflict: request.on_conflict,
                };
            }
        }
    }
}

fn describe(port: &PortReservation, palette: Palette) -> String {
    format!(
        "{}={} ({}){}",
        palette.paint(Style::Heading, &port.name),
        port.port,
        port.env_var,
        optional(port.reason.as_deref(), |r| format!("  {r}"))
    )
}

pub(super) async fn overview(ctx: &CommandContext<LeasesArgs>, filter: SpaceFilter) -> Result<i32> {
    let Some(workspace) = ui::select_workspace_filter(ctx, filter, &listing()).await? else {
        return workspace_overviews(
            ctx,
            async |workspace| {
                leases::ports(SpaceSelector::id(&workspace.id))
                    .send(&ctx.paths)
                    .await
            },
            render_overview,
        )
        .await;
    };
    let overview = leases::ports(workspace.clone()).send(&ctx.paths).await?;
    ctx.show_leases(overview, |overview| {
        render_overview(overview, Palette::stdout(ctx.json))
    })?;
    Ok(0)
}

pub(super) async fn pick_configured(ctx: &Context, workspace: &SpaceSelector) -> Result<String> {
    let catalog = fetch_catalog(ctx, workspace).await?;
    ensure!(
        !catalog.configured.is_empty(),
        "no configured ports; name the port to reserve"
    );
    let entries = catalog
        .configured
        .into_iter()
        .map(|(name, definition)| {
            let label = match definition.port {
                Some(port) => format!("{name} ({port})"),
                None => name.clone(),
            };
            (name, label)
        })
        .collect();
    ui::require_argument(ctx, "port", "name")?;
    ui::pick(ctx, "Port> ", entries)
}

pub(super) fn render_overview(overview: &PortOverview, palette: Palette) {
    for port in &overview.reserved {
        outln!("{}", describe(port, palette));
    }
    if overview.reserved.is_empty() {
        outln!("No reserved ports");
    }
}

pub(super) async fn fetch_catalog(ctx: &Context, workspace: &SpaceSelector) -> Result<PortCatalog> {
    leases::port_catalog(workspace.clone())
        .send(&ctx.paths)
        .await
}

pub(super) fn render_catalog(catalog: &PortCatalog, palette: Palette) {
    outln!(
        "Automatic range: {}-{}; conflicts: {}",
        catalog.start,
        catalog.end,
        catalog.on_conflict
    );
    for (name, definition) in &catalog.configured {
        outln!(
            "{}: {}{} (conflicts: {}){}",
            palette.paint(Style::Heading, name),
            definition
                .port
                .map(|p| p.to_string())
                .unwrap_or_else(|| "automatic".into()),
            optional(definition.env.as_deref(), |env| format!(" {env}")),
            definition.on_conflict.unwrap_or(catalog.on_conflict),
            if definition.requires_approval {
                format!("; approval required ({})", definition.approval_lifetime)
            } else {
                String::new()
            }
        );
    }
}

pub(super) fn listing() -> Acting {
    Acting::request(crate::client::leases::ports)
}
