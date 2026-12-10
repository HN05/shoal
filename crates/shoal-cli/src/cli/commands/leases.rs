use crate::cli::ui::Acting;
use anyhow::{Context as _, Result, ensure};

use super::{
    containers, ports,
    resources::{self, Members},
    secrets, simulators, workspace_overviews,
};
use crate::client::output::leases::{Held, LeaseListing, Leases, Releases};
use crate::{
    cli::{
        args::{
            SpaceFilter,
            resources::{
                AcquireKind, LeaseKind, LeaseOptions, LeasesArgs, PoolSelection, ReleaseEveryArgs,
                ReleaseKind, ReleasePortArgs, ReleaseRepoArgs, ReleaseResourceArgs,
                ReleaseSecretArgs, ReleaseSimArgs,
            },
        },
        context::{CommandContext, Context},
        leaf::{Effect, LeafCommand, Prints},
        output::{Palette, Style},
        ui::{self, Fallback},
    },
    client::leases,
    model::PortRequest,
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    approvals::{ApprovalRequest, Specification, Target},
    resources::{LockMode, ResourceKind, ResourceRequest},
    secrets::SecretRequest,
    sim::SimRequest,
};

pub(super) async fn acquire(
    ctx: Context,
    kind: AcquireKind,
    space: Option<SpaceSelector>,
) -> Result<i32> {
    let holds = matches!(kind, AcquireKind::Hold(_));
    let workspace = select_target(&ctx, acquiring(&kind), holds, space).await?;
    match kind {
        AcquireKind::Hold(args) => {
            let ctx = ctx.typed(&args);
            super::holds::acquire(&ctx, workspace, args.name, args.reason).await
        }
        AcquireKind::Port(args) => {
            let ctx = ctx.typed(&args);
            let name = match args.name {
                Some(name) => name,
                None => ports::pick_configured(&ctx, &workspace).await?,
            };
            let request = PortRequest {
                port: args.port,
                env_var: args.env,
                reason: args.reason,
                on_conflict: args.on_conflict,
            };
            ports::acquire(&ctx, workspace, name, request).await
        }
        AcquireKind::Sim(args) => {
            let ctx = ctx.typed(&args);
            let request = SimRequest {
                clean: args.clean,
                profile: args.profile,
                device: args.device,
                runtime: args.runtime,
                reason: args.lease.reason,
                queue: args.lease.queue,
                ..SimRequest::new(args.lease.name)
            };
            simulators::acquire(&ctx, workspace, request).await
        }
        AcquireKind::Containers(args) => {
            containers::acquire(&ctx.typed(&args), workspace, args.reason).await
        }
        AcquireKind::Resource(args) => {
            let ctx = ctx.typed(&args);
            let pool = match args.pool {
                Some(pool) => pool,
                None => resources::pick_pool(&ctx, &workspace, Members::Locks, "pool").await?,
            };
            let request = resource_request(pool, args.member, args.mode, None, &args.lease);
            resources::acquire(&ctx, workspace, request).await
        }
        AcquireKind::Repo(args) => {
            let ctx = ctx.typed(&args);
            let resource = match args.resource {
                Some(resource) => resource,
                None => {
                    resources::pick_pool(&ctx, &workspace, Members::Repositories, "resource")
                        .await?
                }
            };
            let repo = Some(ResourceKind::Repo);
            let request = resource_request(resource, None, Some(LockMode::Read), repo, &args.lease);
            resources::acquire(&ctx, workspace, request).await
        }
        AcquireKind::Secret(args) => {
            let ctx = ctx.typed(&args);
            secrets::acquire(&ctx, workspace, args.name, args.reason, args.queue).await
        }
    }
}

fn resource_request(
    pool: String,
    member: Option<String>,
    mode: Option<LockMode>,
    kind: Option<ResourceKind>,
    lease: &LeaseOptions,
) -> ResourceRequest {
    ResourceRequest {
        mode,
        kind,
        pool,
        name: lease.name.clone(),
        resource: member,
        reason: lease.reason.clone(),
        queue: lease.queue,
    }
}

/// The space a lease goes to, which `explicit` names or the current space
/// or a picker chooses for `leasing`: any space for a hold, which a chat
/// takes too, else a workspace, as a lease of its worktree.
async fn select_target(
    ctx: &Context,
    leasing: Acting,
    holds: bool,
    explicit: Option<SpaceSelector>,
) -> Result<SpaceSelector> {
    let fallback = Fallback::CurrentDirectory(&leasing);
    match holds {
        true => ui::select_space(ctx, explicit, fallback).await,
        false => ui::select_workspace(ctx, explicit, fallback).await,
    }
}

/// Every lease but a hold is taken on this machine, where the worktree is.
pub(super) fn acquiring(kind: &AcquireKind) -> Acting {
    match kind {
        AcquireKind::Hold(_) => {
            Acting::request(|space| leases::acquire_hold(space, String::new(), None))
        }
        AcquireKind::Port(_) => {
            Acting::here(|space| leases::acquire_port(space, String::new(), PortRequest::default()))
        }
        AcquireKind::Sim(_) => {
            Acting::here(|space| leases::acquire_simulator(space, SimRequest::new(String::new())))
        }
        AcquireKind::Containers(_) => Acting::here(|space| leases::acquire_containers(space, None)),
        AcquireKind::Resource(_) | AcquireKind::Repo(_) => {
            Acting::here(|space| leases::acquire_resource(space, ResourceRequest::default()))
        }
        AcquireKind::Secret(_) => Acting::here(|space| {
            leases::acquire_secret(space, String::new(), SecretRequest::default())
        }),
    }
}

/// A release of any kind sends a port's, which needs what every release but a
/// hold's needs. Every lease but a hold is given back on this machine, where
/// the worktree is.
pub(super) fn releasing(kind: Option<&ReleaseKind>) -> Acting {
    match kind {
        Some(ReleaseKind::Hold(_)) => {
            Acting::request(|space| leases::release_hold(space, String::new()))
        }
        Some(ReleaseKind::Port(_)) | None => {
            Acting::here(|space| leases::release_port(space, String::new()))
        }
        Some(ReleaseKind::Sim(_)) => {
            Acting::here(|space| leases::release_simulator(space, String::new()))
        }
        Some(ReleaseKind::Containers(_)) => Acting::here(leases::release_containers),
        Some(ReleaseKind::Resource(_) | ReleaseKind::Repo(_)) => {
            Acting::here(|space| leases::release_resource(space, String::new(), String::new()))
        }
        Some(ReleaseKind::Secret(_)) => {
            Acting::here(|space| leases::release_secret(space, String::new()))
        }
    }
}

pub(super) async fn release(
    ctx: Context,
    every: ReleaseEveryArgs,
    kind: Option<ReleaseKind>,
    space: Option<SpaceSelector>,
) -> Result<i32> {
    let holds = matches!(kind, Some(ReleaseKind::Hold(_)));
    let workspace = select_target(&ctx, releasing(kind.as_ref()), holds, space).await?;
    match kind {
        None => release_leases(&ctx.typed(&every), &workspace, None).await,
        Some(ReleaseKind::Hold(args)) => {
            super::holds::release(&ctx.typed(&args), workspace, args.name).await
        }
        Some(ReleaseKind::Port(args)) => {
            let ctx = ctx.typed(&args);
            release_leases(&ctx, &workspace, Some(ReleaseKind::Port(args))).await
        }
        Some(ReleaseKind::Sim(args)) => {
            let ctx = ctx.typed(&args);
            release_leases(&ctx, &workspace, Some(ReleaseKind::Sim(args))).await
        }
        Some(ReleaseKind::Containers(args)) => {
            let ctx = ctx.typed(&args);
            release_leases(&ctx, &workspace, Some(ReleaseKind::Containers(args))).await
        }
        Some(ReleaseKind::Resource(args)) => {
            let ctx = ctx.typed(&args);
            release_leases(&ctx, &workspace, Some(ReleaseKind::Resource(args))).await
        }
        Some(ReleaseKind::Repo(args)) => {
            let ctx = ctx.typed(&args);
            release_leases(&ctx, &workspace, Some(ReleaseKind::Repo(args))).await
        }
        Some(ReleaseKind::Secret(args)) => {
            let ctx = ctx.typed(&args);
            release_leases(&ctx, &workspace, Some(ReleaseKind::Secret(args))).await
        }
    }
}

async fn release_leases<C: Prints<Releases>>(
    ctx: &CommandContext<C>,
    workspace: &SpaceSelector,
    kind: Option<ReleaseKind>,
) -> Result<i32> {
    let selected = select_held(ctx, workspace, kind).await?;
    ensure!(!selected.is_empty(), "no leases or requests to release");
    for held in &selected {
        release_one(ctx, workspace, held)
            .await
            .with_context(|| format!("release {held}"))?;
    }
    let text = selected
        .iter()
        .map(|held| format!("Released {held}"))
        .collect::<Vec<_>>()
        .join("\n");
    ctx.emit_styled(Style::Success, &text, Releases { released: selected })?;
    Ok(0)
}

/// A named port or simulator lease is released as named; anything else
/// expands to the workspace's current leases, so a named resource lease must
/// also be of the requested kind.
async fn select_held(
    ctx: &Context,
    workspace: &SpaceSelector,
    kind: Option<ReleaseKind>,
) -> Result<Vec<Held>> {
    match &kind {
        Some(ReleaseKind::Port(ReleasePortArgs { name: Some(name) })) => {
            return Ok(vec![Held::Port { name: name.clone() }]);
        }
        Some(ReleaseKind::Sim(ReleaseSimArgs { name: Some(name) })) => {
            return Ok(vec![Held::Sim { name: name.clone() }]);
        }
        Some(ReleaseKind::Secret(ReleaseSecretArgs { name: Some(name) })) => {
            return Ok(vec![Held::Secret { name: name.clone() }]);
        }
        Some(ReleaseKind::Containers(_)) => return Ok(vec![Held::Containers]),
        _ => {}
    }
    let inspection = crate::client::workspaces::inspect(workspace.clone())
        .send(&ctx.paths)
        .await?;
    let id = inspection.workspace.id.clone();
    let ports = inspection
        .ports
        .into_iter()
        .map(|port| Held::Port { name: port.name });
    let simulators = inspection
        .simulators
        .into_iter()
        .filter(|sim| sim.workspace_id.as_ref() == Some(&inspection.workspace.id))
        .filter_map(|sim| sim.lease_name.map(|name| Held::Sim { name }));
    let resources = inspection.resources.into_iter().map(|lease| {
        if lease.repository.is_some() {
            Held::Repo {
                pool: lease.pool,
                name: lease.name,
            }
        } else {
            Held::Resource {
                pool: lease.pool,
                name: lease.name,
            }
        }
    });
    let containers = leases::containers(Some(workspace.clone()))
        .send(&ctx.paths)
        .await?;
    let containers = (containers.projects.into_iter())
        .filter(|containers| containers.project.state.active())
        .map(|_| Held::Containers);
    let requests = crate::client::approvals::list(&ctx.paths, Some(workspace.clone()))
        .await?
        .into_iter()
        .filter(|request| request.space_id == id && request.active)
        .filter_map(requested);
    let mut selected = Vec::new();
    // Containers stop before the ports they bind go back to the pool.
    let held = containers.chain(ports).chain(simulators).chain(resources);
    for held in held.chain(requests) {
        if matches_kind(&held, kind.as_ref()) && !selected.contains(&held) {
            selected.push(held);
        }
    }
    if let Some(
        ReleaseKind::Resource(ReleaseResourceArgs { selection })
        | ReleaseKind::Repo(ReleaseRepoArgs { selection }),
    ) = &kind
        && let (Some(pool), Some(lease)) = (&selection.pool, &selection.lease)
    {
        ensure!(
            !selected.is_empty(),
            "no {} lease or request {pool}/{lease} in this workspace",
            if matches!(kind, Some(ReleaseKind::Repo(_))) {
                "repo"
            } else {
                "resource"
            }
        );
    }
    Ok(selected)
}

/// Release cancels a pending or denied request even without a lease. Merge
/// and unmerge requests, proposals, push requests, hold requests and
/// requests to take an action belong to what they ask for, not to a lease.
fn requested(request: ApprovalRequest) -> Option<Held> {
    let name = request.name;
    Some(match (request.target, request.specification) {
        (Target::Port(_), _) => Held::Port { name },
        (Target::Simulator, _) => Held::Sim { name },
        (Target::Resource { pool, .. }, Specification::Resource(bound))
            if bound.repository.is_some() =>
        {
            Held::Repo { pool, name }
        }
        (Target::Resource { pool, .. }, _) => Held::Resource { pool, name },
        (Target::Secret(_), _) => Held::Secret { name },
        (
            Target::Merge
            | Target::Unmerge
            | Target::IssueOpen
            | Target::PrOpen
            | Target::Push
            | Target::Hold(_)
            | Target::Action(_),
            _,
        ) => {
            return None;
        }
    })
}

fn matches_kind(held: &Held, kind: Option<&ReleaseKind>) -> bool {
    let selects = |pool: &str, name: &str, selection: &PoolSelection| {
        selection
            .pool
            .as_deref()
            .is_none_or(|wanted| wanted == pool)
            && selection
                .lease
                .as_deref()
                .is_none_or(|wanted| wanted == name)
    };
    match (held, kind) {
        (_, None)
        | (Held::Port { .. }, Some(ReleaseKind::Port(_)))
        | (Held::Sim { .. }, Some(ReleaseKind::Sim(_)))
        | (Held::Containers, Some(ReleaseKind::Containers(_)))
        | (Held::Secret { .. }, Some(ReleaseKind::Secret(_))) => true,
        (
            Held::Resource { pool, name },
            Some(ReleaseKind::Resource(ReleaseResourceArgs { selection })),
        )
        | (Held::Repo { pool, name }, Some(ReleaseKind::Repo(ReleaseRepoArgs { selection }))) => {
            selects(pool, name, selection)
        }
        _ => false,
    }
}

async fn release_one(ctx: &Context, workspace: &SpaceSelector, held: &Held) -> Result<()> {
    let workspace = workspace.to_owned();
    match held {
        Held::Port { name } => {
            leases::release_port(workspace.clone(), name.clone())
                .send(&ctx.paths)
                .await
        }
        Held::Sim { name } => {
            leases::release_simulator(workspace.clone(), name.clone())
                .send(&ctx.paths)
                .await
        }
        Held::Containers => {
            leases::release_containers(workspace.clone())
                .send(&ctx.paths)
                .await
        }
        Held::Resource { pool, name } | Held::Repo { pool, name } => {
            leases::release_resource(workspace.clone(), pool.clone(), name.clone())
                .send(&ctx.paths)
                .await
        }
        Held::Secret { name } => {
            leases::release_secret(workspace.clone(), name.clone())
                .send(&ctx.paths)
                .await
        }
    }
}

impl LeafCommand for LeasesArgs {
    const PATH: &'static [&'static str] = &["leases"];
    const EFFECT: Effect = Effect::Read;
    type Output = LeaseListing;
}

impl LeafCommand for ReleaseEveryArgs {
    const PATH: &'static [&'static str] = &["release"];
    const EFFECT: Effect = Effect::Action;
    type Output = Releases;
}

impl LeafCommand for ReleasePortArgs {
    const PATH: &'static [&'static str] = &["release", "port"];
    const EFFECT: Effect = Effect::Action;
    type Output = Releases;
}

impl LeafCommand for ReleaseSimArgs {
    const PATH: &'static [&'static str] = &["release", "sim"];
    const EFFECT: Effect = Effect::Action;
    type Output = Releases;
}

impl LeafCommand for crate::cli::args::resources::ReleaseContainersArgs {
    const PATH: &'static [&'static str] = &["release", "containers"];
    const EFFECT: Effect = Effect::Action;
    type Output = Releases;
}

impl LeafCommand for ReleaseResourceArgs {
    const PATH: &'static [&'static str] = &["release", "resource"];
    const EFFECT: Effect = Effect::Action;
    type Output = Releases;
}

impl LeafCommand for ReleaseRepoArgs {
    const PATH: &'static [&'static str] = &["release", "repo"];
    const EFFECT: Effect = Effect::Action;
    type Output = Releases;
}

impl LeafCommand for ReleaseSecretArgs {
    const PATH: &'static [&'static str] = &["release", "secret"];
    const EFFECT: Effect = Effect::Action;
    type Output = Releases;
}

pub(super) async fn show(
    ctx: &CommandContext<LeasesArgs>,
    kind: Option<LeaseKind>,
    filter: SpaceFilter,
) -> Result<i32> {
    match kind {
        Some(LeaseKind::Hold) => super::holds::list(ctx, filter).await,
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
            ctx.show(leases, |leases| {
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
