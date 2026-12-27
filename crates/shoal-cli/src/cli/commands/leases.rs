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
                AcquireKind, AcquireLease, LeaseKind, LeaseOptions, LeasesArgs, PoolSelection,
                ReleaseEveryArgs, ReleaseKind, ReleaseLease, ReleasePortArgs, ReleaseRepoArgs,
                ReleaseResourceArgs, ReleaseSecretArgs, ReleaseSimArgs,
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
    match kind {
        AcquireKind::Hold(args) => {
            super::holds::acquire(&ctx.typed(&args), args, space.as_ref()).await
        }
        AcquireKind::Lease(lease) => acquire_lease(ctx, lease, space).await,
    }
}

async fn acquire_lease(
    ctx: Context,
    kind: AcquireLease,
    space: Option<SpaceSelector>,
) -> Result<i32> {
    let workspace = ui::select_workspace(&ctx, space, Fallback::Picker(&acquiring(&kind))).await?;
    match kind {
        AcquireLease::Port(args) => {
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
        AcquireLease::Sim(args) => {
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
        AcquireLease::Containers(args) => {
            containers::acquire(&ctx.typed(&args), workspace, args.reason).await
        }
        AcquireLease::Resource(args) => {
            let ctx = ctx.typed(&args);
            let pool = match args.pool {
                Some(pool) => pool,
                None => resources::pick_pool(&ctx, &workspace, Members::Locks, "pool").await?,
            };
            let request = resource_request(pool, args.member, args.mode, None, &args.lease);
            resources::acquire(&ctx, workspace, request).await
        }
        AcquireLease::Repo(args) => {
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
        AcquireLease::Secret(args) => {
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

/// Every lease is taken on this machine, where the worktree is.
pub(super) fn acquiring(kind: &AcquireLease) -> Acting {
    match kind {
        AcquireLease::Port(_) => {
            Acting::here(|space| leases::acquire_port(space, String::new(), PortRequest::default()))
        }
        AcquireLease::Sim(_) => {
            Acting::here(|space| leases::acquire_simulator(space, SimRequest::new(String::new())))
        }
        AcquireLease::Containers(_) => {
            Acting::here(|space| leases::acquire_containers(space, None))
        }
        AcquireLease::Resource(_) | AcquireLease::Repo(_) => {
            Acting::here(|space| leases::acquire_resource(space, ResourceRequest::default()))
        }
        AcquireLease::Secret(_) => Acting::here(|space| {
            leases::acquire_secret(space, String::new(), SecretRequest::default())
        }),
    }
}

/// A release of any kind sends a port's, which needs what every release needs.
/// Every lease is given back on this machine, where the worktree is.
pub(super) fn releasing(kind: Option<&ReleaseLease>) -> Acting {
    match kind {
        Some(ReleaseLease::Port(_)) | None => {
            Acting::here(|space| leases::release_port(space, String::new()))
        }
        Some(ReleaseLease::Sim(_)) => {
            Acting::here(|space| leases::release_simulator(space, String::new()))
        }
        Some(ReleaseLease::Containers(_)) => Acting::here(leases::release_containers),
        Some(ReleaseLease::Resource(_) | ReleaseLease::Repo(_)) => {
            Acting::here(|space| leases::release_resource(space, String::new(), String::new()))
        }
        Some(ReleaseLease::Secret(_)) => {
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
    let lease = match kind {
        Some(ReleaseKind::Hold(args)) => {
            return super::holds::release(&ctx.typed(&args), args, space.as_ref()).await;
        }
        Some(ReleaseKind::Lease(lease)) => Some(lease),
        None => None,
    };
    release_selected(ctx, every, lease, space).await
}

async fn release_selected(
    ctx: Context,
    every: ReleaseEveryArgs,
    kind: Option<ReleaseLease>,
    space: Option<SpaceSelector>,
) -> Result<i32> {
    let workspace =
        ui::select_workspace(&ctx, space, Fallback::Picker(&releasing(kind.as_ref()))).await?;
    match kind {
        None => release_leases(&ctx.typed(&every), &workspace, None).await,
        Some(ReleaseLease::Port(args)) => {
            let ctx = ctx.typed(&args);
            release_leases(&ctx, &workspace, Some(ReleaseLease::Port(args))).await
        }
        Some(ReleaseLease::Sim(args)) => {
            let ctx = ctx.typed(&args);
            release_leases(&ctx, &workspace, Some(ReleaseLease::Sim(args))).await
        }
        Some(ReleaseLease::Containers(args)) => {
            let ctx = ctx.typed(&args);
            release_leases(&ctx, &workspace, Some(ReleaseLease::Containers(args))).await
        }
        Some(ReleaseLease::Resource(args)) => {
            let ctx = ctx.typed(&args);
            release_leases(&ctx, &workspace, Some(ReleaseLease::Resource(args))).await
        }
        Some(ReleaseLease::Repo(args)) => {
            let ctx = ctx.typed(&args);
            release_leases(&ctx, &workspace, Some(ReleaseLease::Repo(args))).await
        }
        Some(ReleaseLease::Secret(args)) => {
            let ctx = ctx.typed(&args);
            release_leases(&ctx, &workspace, Some(ReleaseLease::Secret(args))).await
        }
    }
}

async fn release_leases<C: Prints<Releases>>(
    ctx: &CommandContext<C>,
    workspace: &SpaceSelector,
    kind: Option<ReleaseLease>,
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
    kind: Option<ReleaseLease>,
) -> Result<Vec<Held>> {
    match &kind {
        Some(ReleaseLease::Port(ReleasePortArgs { name: Some(name) })) => {
            return Ok(vec![Held::Port { name: name.clone() }]);
        }
        Some(ReleaseLease::Sim(ReleaseSimArgs { name: Some(name) })) => {
            return Ok(vec![Held::Sim { name: name.clone() }]);
        }
        Some(ReleaseLease::Secret(ReleaseSecretArgs { name: Some(name) })) => {
            return Ok(vec![Held::Secret { name: name.clone() }]);
        }
        Some(ReleaseLease::Containers(_)) => return Ok(vec![Held::Containers]),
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
        ReleaseLease::Resource(ReleaseResourceArgs { selection })
        | ReleaseLease::Repo(ReleaseRepoArgs { selection }),
    ) = &kind
        && let (Some(pool), Some(lease)) = (&selection.pool, &selection.lease)
    {
        ensure!(
            !selected.is_empty(),
            "no {} lease or request {pool}/{lease} in this workspace",
            if matches!(kind, Some(ReleaseLease::Repo(_))) {
                "repo"
            } else {
                "resource"
            }
        );
    }
    Ok(selected)
}

/// Release cancels a pending or denied request even without a lease. Merge
/// and unmerge requests, proposals, push requests and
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
            | Target::LabelChange
            | Target::Action(_),
            _,
        ) => {
            return None;
        }
    })
}

fn matches_kind(held: &Held, kind: Option<&ReleaseLease>) -> bool {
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
        | (Held::Port { .. }, Some(ReleaseLease::Port(_)))
        | (Held::Sim { .. }, Some(ReleaseLease::Sim(_)))
        | (Held::Containers, Some(ReleaseLease::Containers(_)))
        | (Held::Secret { .. }, Some(ReleaseLease::Secret(_))) => true,
        (
            Held::Resource { pool, name },
            Some(ReleaseLease::Resource(ReleaseResourceArgs { selection })),
        )
        | (Held::Repo { pool, name }, Some(ReleaseLease::Repo(ReleaseRepoArgs { selection }))) => {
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
    type Output = crate::client::output::Listing<LeaseListing>;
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

mod listing;
pub(super) use listing::show;
