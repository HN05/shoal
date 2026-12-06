//! `shoal queue start` and `cancel`.
use anyhow::{Result, ensure};

use super::selection::{self, Selected, Target};
use crate::client::queue;
use crate::{
    cli::{
        context::{CommandContext, Context},
        leaf::Prints,
    },
    model::{MachineEntry, QueueEntry},
    state::QueueKind,
};
use shoal_protocol::{model::PooledEntry, space_names::SpaceSelector};

/// Start the entry now, regardless of the limits.
pub(super) async fn start<C: Prints<QueueEntry>>(
    ctx: &CommandContext<C>,
    entry: Option<String>,
    attach: bool,
) -> Result<i32> {
    require_scope_token(ctx)?;
    let limits = crate::config::permissions::PermissionKey::Limits;
    crate::cli::commands::authorization::authorize_key(ctx, limits).await?;
    ensure!(!attach || ctx.on_terminal(), "--attach requires a terminal");
    if let Some(named) = &entry
        && let Some(code) = start_pooled(ctx, named, attach).await?
    {
        return Ok(code);
    }
    let offered = |listed: &MachineEntry| !attach || super::attach::offered(listed);
    let selected = selection::selected_among(ctx, entry, "Start> ", offered).await?;
    if attach {
        super::attach::require_session(&selected)?;
    }
    let machine = selected.machine.clone();
    let entry = queue::start(&ctx.paths, selected.id.clone(), machine).await?;
    ctx.emit(
        &format!("Starting {} from the agent queue", entry.name),
        entry.clone(),
    )?;
    if attach {
        return super::attach::started(ctx, &entry, &selected).await;
    }
    Ok(0)
}

/// Cancel the entry or pooled start `entry` names, else the one picked.
pub(super) async fn cancel<C: Prints<QueueEntry> + Prints<PooledEntry>>(
    ctx: &CommandContext<C>,
    entry: Option<String>,
) -> Result<i32> {
    require_scope_token(ctx)?;
    let target = selection::target(ctx, entry, "Cancel> ").await?;
    cancel_target(ctx, target).await
}

/// Cancel `target`: remove an entry from its queue, or take a start out of
/// the hub's pool.
pub(super) async fn cancel_target<C: Prints<QueueEntry> + Prints<PooledEntry>>(
    ctx: &CommandContext<C>,
    target: Target,
) -> Result<i32> {
    require_scope_token(ctx)?;
    match target {
        Target::Entry(selected) => remove(ctx, *selected).await,
        Target::Pooled(space) => cancel_pooled(ctx, space).await,
    }
}

/// A restore's agent stays stopped.
async fn remove<C: Prints<QueueEntry>>(ctx: &CommandContext<C>, selected: Selected) -> Result<i32> {
    let entry = queue::remove(&ctx.paths, selected.id, selected.machine).await?;
    let space = match &entry.space_id {
        Some(id) => crate::client::spaces::shown(&ctx.paths, id)
            .await
            .to_string(),
        None => String::new(),
    };
    let message = match entry.kind {
        QueueKind::Launch => format!("Removed {} from the agent queue", entry.name),
        QueueKind::Restore => format!(
            "Removed the restore of {} from the agent queue; resume it with shoal resume {space}",
            entry.name
        ),
        QueueKind::Job => format!(
            "Passed over {}; the forge keeps it for other runners",
            entry.name
        ),
        QueueKind::Command => format!(
            "Cancelled shoal run {} in {}",
            entry.command.as_deref().unwrap_or_default(),
            entry.name
        ),
        QueueKind::SeedBuild => {
            "Cancelled the seed build; it builds again once readings are healthy".into()
        }
    };
    ctx.emit(&message, entry)?;
    Ok(0)
}

/// Claim the CI job that waits in the hub's pool, whose space `named`
/// names, for this machine and start it; none for any other entry.
async fn start_pooled<C: Prints<QueueEntry>>(
    ctx: &CommandContext<C>,
    named: &str,
    attach: bool,
) -> Result<Option<i32>> {
    let queues = crate::client::queue::everywhere(&ctx.paths).await?;
    let Some(space) = queues
        .find_pooled(named)
        .filter(|space| space.task.is_some())
    else {
        return Ok(None);
    };
    // Refused before the claim, which starts the job.
    ensure!(!attach, "{} starts no agent session to attach", space.name);
    let entry = crate::client::queue::start_pooled(&ctx.paths, space.id.clone()).await?;
    let message = format!(
        "Starting {} from the hub's pool on this machine",
        entry.name
    );
    ctx.emit(&message, entry)?;
    Ok(Some(0))
}

/// Take the start that waits in the hub's pool for `space` out of the
/// pool. One a machine claimed meanwhile is refused, since its space no
/// longer waits.
async fn cancel_pooled<C: Prints<PooledEntry>>(
    ctx: &CommandContext<C>,
    space: PooledEntry,
) -> Result<i32> {
    let selector = SpaceSelector::id(&space.id);
    crate::client::queue::cancel_pooled(&ctx.paths, selector).await?;
    let message = format!(
        "Took space {} {} out of the hub's pool",
        space.number, space.name
    );
    ctx.emit(&message, space)?;
    Ok(0)
}

/// Refuse a workspace process that cleared its scope token, which the
/// daemon would take for the user; with the token it confines the change.
fn require_scope_token(ctx: &Context) -> Result<()> {
    ensure!(
        !ctx.inherits_scope() || ctx.paths.is_scoped(),
        "workspace processes change the agent queue only with their scope token"
    );
    Ok(())
}
