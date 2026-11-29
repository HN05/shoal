//! `shoal catalog`: what each lease kind offers.
use crate::cli::ui::Acting;
use anyhow::Result;

use super::{
    containers, ports,
    resources::{self, Members},
    secrets, simulators,
};
use crate::cli::{
    args::resources::{CatalogArgs, CatalogKind},
    context::CommandContext,
    leaf::{LeafCommand, Prints},
    output::{Palette, Style},
    ui::{self, Fallback},
};
use crate::client::output::catalog::{Catalog, Catalogs};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for CatalogArgs {
    const PATH: &'static [&'static str] = &["catalog"];
    type Output = Catalogs;
}

pub(super) async fn show(
    ctx: &CommandContext<CatalogArgs>,
    kind: Option<CatalogKind>,
    workspace: Option<SpaceSelector>,
) -> Result<i32> {
    let workspace =
        ui::select_workspace(ctx, workspace, Fallback::CurrentDirectory(&reading())).await?;
    match kind {
        Some(CatalogKind::Port) => {
            let catalog = ports::fetch_catalog(ctx, &workspace).await?;
            display(ctx, catalog, ports::render_catalog)
        }
        Some(CatalogKind::Sim) => {
            let catalog = simulators::fetch_catalog(ctx, &workspace).await?;
            display(ctx, catalog, simulators::render_catalog)
        }
        Some(CatalogKind::Containers) => {
            let catalog = containers::fetch_catalog(ctx, &workspace).await?;
            display(ctx, catalog, containers::render_catalog)
        }
        Some(CatalogKind::Resource) => {
            let catalog = resources::fetch_catalog(ctx, &workspace, Members::Locks).await?;
            display(ctx, catalog, resources::render_catalog)
        }
        Some(CatalogKind::Repo) => {
            let catalog = resources::fetch_catalog(ctx, &workspace, Members::Repositories).await?;
            display(ctx, catalog, resources::render_catalog)
        }
        Some(CatalogKind::Secret) => {
            let catalog = secrets::fetch_catalog(ctx, &workspace).await?;
            display(ctx, catalog, secrets::render_catalog)
        }
        None => {
            let catalog = Catalog {
                ports: ports::fetch_catalog(ctx, &workspace).await?,
                simulators: simulators::fetch_catalog(ctx, &workspace).await?,
                containers: containers::fetch_catalog(ctx, &workspace).await?,
                resources: resources::fetch_catalog(ctx, &workspace, Members::All).await?,
                secrets: secrets::fetch_catalog(ctx, &workspace).await?,
            };
            display(ctx, catalog, render_catalog)
        }
    }
}

fn display<T>(ctx: &CommandContext<CatalogArgs>, catalog: T, render: fn(&T, Palette)) -> Result<i32>
where
    CatalogArgs: Prints<T>,
{
    ctx.show(catalog, |catalog| {
        render(catalog, Palette::stdout(ctx.json))
    })?;
    Ok(0)
}

fn render_catalog(catalog: &Catalog, palette: Palette) {
    outln!("{}", palette.paint(Style::Heading, "Ports"));
    ports::render_catalog(&catalog.ports, palette);
    outln!("{}", palette.paint(Style::Heading, "Simulators"));
    simulators::render_catalog(&catalog.simulators, palette);
    outln!("{}", palette.paint(Style::Heading, "Containers"));
    containers::render_catalog(&catalog.containers, palette);
    outln!("{}", palette.paint(Style::Heading, "Resources"));
    resources::render_catalog(&catalog.resources, palette);
    outln!("{}", palette.paint(Style::Heading, "Secrets"));
    secrets::render_catalog(&catalog.secrets, palette);
}

pub(super) fn reading() -> Acting {
    Acting::request(crate::client::leases::port_catalog)
}
