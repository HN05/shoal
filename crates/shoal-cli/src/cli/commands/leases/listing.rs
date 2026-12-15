use super::*;
use crate::client::output::Listing;

impl CommandContext<LeasesArgs> {
    pub(in crate::cli::commands) fn show_leases<T: Into<LeaseListing>>(
        &self,
        value: T,
        render: impl FnOnce(&T),
    ) -> Result<()> {
        let machine = self.paths.listing_machine();
        if self.json {
            return self.emit("", Listing::new(machine, value.into()));
        }
        super::super::listing_machine::heading(machine);
        render(&value);
        Ok(())
    }
}

pub(in crate::cli::commands) async fn show(
    ctx: &CommandContext<LeasesArgs>,
    kind: Option<LeaseKind>,
    filter: SpaceFilter,
) -> Result<i32> {
    match kind {
        Some(LeaseKind::Hold) => super::super::holds::list(ctx, filter).await,
        Some(LeaseKind::Port) => ports::overview(ctx, filter).await,
        Some(LeaseKind::Sim) => simulators::overview(ctx, filter).await,
        Some(LeaseKind::Containers) => containers::overview(ctx, filter).await,
        Some(LeaseKind::Resource) => resources::overview(ctx, filter, Members::Locks).await,
        Some(LeaseKind::Repo) => resources::overview(ctx, filter, Members::Repositories).await,
        None => {
            let Some(workspace) =
                ui::select_workspace_filter(ctx, filter, &ports::listing()).await?
            else {
                return workspace_overviews(
                    ctx,
                    async |workspace| fetch_leases(ctx, &SpaceSelector::id(&workspace.id)).await,
                    render_leases,
                )
                .await;
            };
            let leases = fetch_leases(ctx, &workspace).await?;
            ctx.show_leases(leases, |leases| {
                render_leases(leases, Palette::stdout(ctx.json))
            })?;
            Ok(0)
        }
    }
}

async fn fetch_leases(ctx: &Context, workspace: &SpaceSelector) -> Result<Leases> {
    let ports = leases::ports(workspace.clone()).send(&ctx.paths).await?;
    let simulators = leases::simulators(Some(workspace.clone()))
        .send(&ctx.paths)
        .await?;
    let containers = containers::fetch_overview(ctx, workspace).await?;
    let resources = resources::fetch_overview(ctx, workspace.to_owned(), Members::All).await?;
    Ok(Leases {
        workspace: ports.workspace.clone(),
        ports,
        simulators,
        containers,
        resources,
    })
}

/// Simulators and containers appear only where they exist.
fn render_leases(leases: &Leases, palette: Palette) {
    outln!("{}", palette.paint(Style::Heading, "Ports"));
    ports::render_overview(&leases.ports, palette);
    let simulators = &leases.simulators;
    if !simulators.simulators.is_empty() {
        outln!("{}", palette.paint(Style::Heading, "Simulators"));
        simulators::render_overview(simulators, palette);
    }
    if !leases.containers.projects.is_empty() {
        outln!("{}", palette.paint(Style::Heading, "Containers"));
        containers::render_overview(&leases.containers, palette);
    }
    outln!("{}", palette.paint(Style::Heading, "Resources"));
    resources::render_overview(&leases.resources, palette);
}
