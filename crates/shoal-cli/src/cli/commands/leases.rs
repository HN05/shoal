use anyhow::{Result, ensure};
use shoal_protocol::{
    resources::{LockMode, ResourceKind, ResourceRequest},
    secrets::SecretRequest,
    sim::SimRequest,
    space_names::SpaceSelector,
};
use shoal_selectors::LeaseKind;

use super::{
    containers, ports,
    resources::{self, Members},
    secrets, simulators, workspace_overviews,
};
use crate::{
    cli::{
        args::{
            SpaceFilter,
            lease_paths::{LeaseArg, LeasePath, Wanted},
            resources::{AcquireArgs, LeaseKind as ListedKind, LeasesArgs},
        },
        context::{CommandContext, Context},
        leaf::{Effect, LeafCommand},
        output::{Palette, Style},
        ui::{self, Acting, Fallback},
    },
    client::{
        leases,
        output::leases::{Acquired, LeaseListing, Leases},
    },
    model::PortRequest,
};

/// Exit 2 means nothing was acquired: it is busy, waits for approval or was
/// denied it, or a port has only a suggestion. A queued request returns only
/// once acquired or denied.
impl LeafCommand for AcquireArgs {
    const PATH: &'static [&'static str] = &["acquire"];
    const EFFECT: Effect = Effect::Action;
    type Output = Acquired;
}

impl LeafCommand for LeasesArgs {
    const PATH: &'static [&'static str] = &["leases"];
    const EFFECT: Effect = Effect::Read;
    type Output = crate::client::output::Listing<LeaseListing>;
}

pub(super) async fn acquire(ctx: Context, args: AcquireArgs) -> Result<i32> {
    let ctx = ctx.typed(&args);
    match args.lease.clone() {
        LeaseArg::Thread(thread) => {
            ensure_only_a_thread(&args)?;
            super::holds::acquire(&ctx, thread, args.reason).await
        }
        LeaseArg::Leases(path) => acquire_lease(&ctx, path, args).await,
    }
}

/// A thread's selector names its space, and a hold takes only a reason.
fn ensure_only_a_thread(args: &AcquireArgs) -> Result<()> {
    if let Some(option) = args.given().first() {
        anyhow::bail!("{} does not fit a hold on a thread", option.flag());
    }
    ensure_no_space(args.space.is_some() || args.by_item != Default::default())
}

fn ensure_no_space(given: bool) -> Result<()> {
    ensure!(
        !given,
        "a hold keeps a thread, not a space; name the thread with its space, as s3/t2 does, and \
         drop --space, --pr and --issue"
    );
    Ok(())
}

async fn acquire_lease(
    ctx: &CommandContext<AcquireArgs>,
    path: LeasePath,
    args: AcquireArgs,
) -> Result<i32> {
    let given = args.given();
    let space = path.space_or(args.space)?;
    let kind = path.named.kind();
    let wanted = (path.named.with_name(args.name.as_deref())?).wanted(&given)?;
    let space = ui::given_space(ctx, space, args.by_item).await?;
    let workspace = ui::select_workspace(ctx, space, Fallback::Picker(&acquiring(kind))).await?;
    let permit = |pool, name, resource, mode, kind| ResourceRequest {
        mode,
        kind,
        pool,
        name,
        resource,
        reason: args.reason.clone(),
        queue: args.queue,
    };
    match wanted {
        Wanted::Port { name } => {
            let name = match name {
                Some(name) => name,
                None => ports::pick_configured(ctx, &workspace).await?,
            };
            let request = PortRequest {
                port: args.port,
                env_var: args.env,
                reason: args.reason,
                on_conflict: args.on_conflict,
            };
            ports::acquire(ctx, workspace, name, request).await
        }
        Wanted::Sim { name } => {
            let request = SimRequest {
                clean: args.clean,
                profile: args.profile,
                device: args.device,
                runtime: args.runtime,
                reason: args.reason,
                queue: args.queue,
                ..SimRequest::new(name)
            };
            simulators::acquire(ctx, workspace, request).await
        }
        Wanted::Containers => containers::acquire(ctx, workspace, args.reason).await,
        Wanted::Resource { pool, name } => {
            let pool = match pool {
                Some(pool) => pool,
                None => resources::pick_pool(ctx, &workspace, Members::Locks).await?,
            };
            let request = permit(pool, name, args.member.clone(), args.mode, None);
            resources::acquire(ctx, workspace, request).await
        }
        Wanted::Repo { resource, name } => {
            let pool = match resource {
                Some(resource) => resource,
                None => resources::pick_pool(ctx, &workspace, Members::Repositories).await?,
            };
            let (mode, kind) = (Some(LockMode::Read), Some(ResourceKind::Repo));
            resources::acquire(ctx, workspace, permit(pool, name, None, mode, kind)).await
        }
        Wanted::Secret { name } => {
            secrets::acquire(ctx, workspace, name, args.reason, args.queue).await
        }
    }
}

/// Every lease is taken on this machine, where the worktree is.
pub(super) fn acquiring(kind: Option<LeaseKind>) -> Acting {
    match kind {
        Some(LeaseKind::Ports) | None => {
            Acting::here(|space| leases::acquire_port(space, String::new(), PortRequest::default()))
        }
        Some(LeaseKind::Sims) => {
            Acting::here(|space| leases::acquire_simulator(space, SimRequest::new(String::new())))
        }
        Some(LeaseKind::Containers) => {
            Acting::here(|space| leases::acquire_containers(space, None))
        }
        Some(LeaseKind::Resources | LeaseKind::Repos) => {
            Acting::here(|space| leases::acquire_resource(space, ResourceRequest::default()))
        }
        Some(LeaseKind::Secrets) => Acting::here(|space| {
            leases::acquire_secret(space, String::new(), SecretRequest::default())
        }),
    }
}

mod release;
pub(super) use release::{release, releasing};

mod listing;
pub(super) use listing::show;

#[cfg(test)]
mod tests;
