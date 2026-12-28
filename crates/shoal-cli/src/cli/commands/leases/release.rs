//! `shoal release`. It finds what a path names once, and releases exactly
//! that, so a lease acquired meanwhile stays.
use anyhow::{Error, Result, anyhow, bail, ensure};
use shoal_protocol::{
    approvals::{ApprovalRequest, Specification, Target},
    space_names::SpaceSelector,
};
use shoal_selectors::LeaseKind;

use crate::{
    cli::{
        args::{
            lease_paths::{LeaseArg, LeasePath, Named},
            resources::ReleaseArgs,
        },
        context::Context,
        leaf::{Effect, LeafCommand},
        output::Style,
        ui::{self, Acting, Fallback},
    },
    client::{
        leases,
        output::leases::{Held, ReleaseOutcome, Releases},
    },
};

impl LeafCommand for ReleaseArgs {
    const PATH: &'static [&'static str] = &["release"];
    const EFFECT: Effect = Effect::Action;
    type Output = ReleaseOutcome;

    fn answer(&self) -> Option<bool> {
        Some(self.confirmation.yes)
    }
}

/// Every lease is given back on this machine, where the worktree is. A
/// release of every kind sends a port's, which needs what each release needs.
pub(in crate::cli::commands) fn releasing(kind: Option<LeaseKind>) -> Acting {
    match kind {
        Some(LeaseKind::Ports) | None => {
            Acting::here(|space| leases::release_port(space, String::new()))
        }
        Some(LeaseKind::Sims) => {
            Acting::here(|space| leases::release_simulator(space, String::new()))
        }
        Some(LeaseKind::Containers) => Acting::here(leases::release_containers),
        Some(LeaseKind::Resources | LeaseKind::Repos) => {
            Acting::here(|space| leases::release_resource(space, String::new(), String::new()))
        }
        Some(LeaseKind::Secrets) => {
            Acting::here(|space| leases::release_secret(space, String::new()))
        }
    }
}

pub(in crate::cli::commands) async fn release(ctx: Context, args: ReleaseArgs) -> Result<i32> {
    let ctx = ctx.typed(&args);
    let path = match args.lease {
        Some(LeaseArg::Thread(thread)) => {
            ensure!(
                args.name.is_none(),
                "--name does not fit a hold on a thread"
            );
            super::ensure_no_space(args.space.is_some() || args.by_item != Default::default())?;
            return super::super::holds::release(&ctx, thread).await;
        }
        Some(LeaseArg::Leases(path)) => path,
        None => LeasePath {
            space: None,
            named: Named::Every,
        },
    };
    let space = path.space_or(args.space)?;
    let named = path.named.with_name(args.name.as_deref())?;
    let space = ui::given_space(&ctx, space, args.by_item).await?;
    let picker = releasing(named.kind());
    let workspace = ui::select_workspace(&ctx, space, Fallback::Picker(&picker)).await?;
    let selected = matching(held(&ctx, &workspace).await?, &named);
    ensure!(
        !selected.is_empty(),
        "the space holds and requests nothing that {named} names"
    );
    confirm(&ctx, &named, &selected)?;
    let released = release_each(&ctx, &workspace, selected).await?;
    let text: Vec<String> = (released.iter())
        .map(|held| format!("Released {held}"))
        .collect();
    ctx.emit_styled(Style::Success, &text.join("\n"), Releases { released })?;
    Ok(0)
}

/// Those of `held` that `named` names, each once.
fn matching(held: Vec<Held>, named: &Named) -> Vec<Held> {
    let mut selected = Vec::new();
    for held in held {
        let (kind, name) = held.path();
        if named.names(kind, name.as_deref()) && !selected.contains(&held) {
            selected.push(held);
        }
    }
    selected
}

/// A path that names a set of leases lists them and asks, whatever it holds,
/// as [Confirmations](../../../../../../docs/design/cli.md#confirmations)
/// says.
fn confirm(ctx: &Context, named: &Named, selected: &[Held]) -> Result<()> {
    if named.is_one() {
        return Ok(());
    }
    let listing = listing(named, selected);
    if ctx.answered == Some(true) {
        if !ctx.json {
            eprint!("{listing}");
        }
        return Ok(());
    }
    let question = format!("{listing}Release each?");
    ensure!(ui::confirm(ctx, &question, "--yes")?, "canceled");
    Ok(())
}

fn listing(named: &Named, selected: &[Held]) -> String {
    let lines: String = (selected.iter())
        .map(|held| format!("\n  {held}"))
        .collect();
    let count = match selected.len() {
        1 => "1 lease or request".to_owned(),
        count => format!("{count} leases and requests"),
    };
    format!("{named} names {count}:{lines}\n")
}

/// Releases what of `selected` is still held. One that fails keeps none of
/// the others from being released, but ports stay with containers that may
/// still bind them.
async fn release_each(
    ctx: &Context,
    workspace: &SpaceSelector,
    selected: Vec<Held>,
) -> Result<Vec<Held>> {
    let mut released = Vec::new();
    let mut failed = Vec::new();
    for each in selected {
        let outcome = match may_be_bound(&each, &failed) {
            true => Err(anyhow!("the containers that may use it did not stop")),
            false => release_one(ctx, workspace, &each).await,
        };
        match outcome {
            Ok(()) => released.push(each),
            Err(error) => failed.push((each, error)),
        }
    }
    if failed.is_empty() {
        return Ok(released);
    }
    let (kept, gone) = match held(ctx, workspace).await {
        Ok(held) => settle(failed, &held),
        Err(error) => {
            eprintln!("warning: read what the space still holds: {error:#}");
            (failed, Vec::new())
        }
    };
    for each in gone {
        eprintln!("warning: {each} was already released");
    }
    if kept.is_empty() {
        return Ok(released);
    }
    for released in released {
        eprintln!("released {released}");
    }
    let failures: Vec<String> = (kept.iter())
        .map(|(each, error)| format!("release {each}: {error:#}"))
        .collect();
    bail!("{}", failures.join("\n"))
}

/// Whether `lease` is a port that containers among those that `failed` to
/// release may still bind.
fn may_be_bound(lease: &Held, failed: &[(Held, Error)]) -> bool {
    matches!(lease, Held::Port { .. })
        && (failed.iter()).any(|(each, _)| matches!(each, Held::Containers))
}

/// Of the leases whose release `failed`, those the space still holds, and
/// those something else released first.
fn settle(failed: Vec<(Held, Error)>, held: &[Held]) -> (Vec<(Held, Error)>, Vec<Held>) {
    let (kept, gone): (Vec<_>, Vec<_>) =
        (failed.into_iter()).partition(|(each, _)| held.contains(each));
    (kept, gone.into_iter().map(|(each, _)| each).collect())
}

/// What the space holds and the requests it has for more, containers first,
/// which stop before the ports they bind go back to the pool.
async fn held(ctx: &Context, workspace: &SpaceSelector) -> Result<Vec<Held>> {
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
    let held = containers.chain(ports).chain(simulators).chain(resources);
    Ok(held.chain(requests).collect())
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

#[cfg(test)]
mod tests;
