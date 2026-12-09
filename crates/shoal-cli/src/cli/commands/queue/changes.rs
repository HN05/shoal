//! `shoal queue start` and `cancel`.
use anyhow::{Result, ensure};
use shoal_selectors::Selector;

use super::selection::{self, Selected, Target};
use crate::client::output::queue::Granted;
use crate::client::queue;
use crate::{
    cli::{
        context::{CommandContext, Context},
        leaf::Prints,
    },
    model::{MachineEntry, QueueEntry},
    state::QueueKind,
};
use shoal_protocol::{hub::MachineSelector, model::PooledEntry, space_names::SpaceSelector};

/// How `shoal queue start` starts what it picks.
#[derive(Debug, Clone, Default)]
pub(super) struct Starting {
    /// Attach this terminal to the agent's session.
    pub attach: bool,
    /// The machine a pooled start goes to, else the hub's placement picks.
    pub machine: Option<MachineSelector>,
}

/// Start the entry or pooled start `entry` names, else the entry picked,
/// now, regardless of the limits.
pub(super) async fn start<C: Prints<QueueEntry> + Prints<Granted>>(
    ctx: &CommandContext<C>,
    entry: Option<String>,
    starting: Starting,
) -> Result<i32> {
    require_scope_token(ctx)?;
    let attach = starting.attach;
    ensure!(!attach || ctx.on_terminal(), "--attach requires a terminal");
    if let Some(pooled) = selection::named_pooled(ctx, entry.as_deref()).await? {
        ensure!(!attach, "--attach applies to an entry of a machine's queue");
        return match pooled.task {
            Some(_) => start_pooled_job(ctx, pooled, starting.machine).await,
            None => {
                authorize_elsewhere(ctx).await?;
                grant_pooled(ctx, pooled, starting.machine).await
            }
        };
    }
    ensure!(
        starting.machine.is_none(),
        "--machine applies to a start that waits in the hub's pool"
    );
    let offered = |listed: &MachineEntry| !attach || super::attach::offered(listed);
    let selected = selection::selected_among(ctx, entry, "Start> ", offered).await?;
    if selected.machine.is_some() {
        authorize_elsewhere(ctx).await?;
    }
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

/// Have the command carry an approval of its start ahead of the queue
/// where the hub or another machine decides the start. Neither asks this
/// space's coordinator, so this machine asks before they check the scope.
/// This machine's daemon asks for its own entries after their scope check.
async fn authorize_elsewhere(ctx: &Context) -> Result<()> {
    let skip_queue = crate::config::permissions::PermissionKey::SkipQueue;
    crate::cli::commands::authorization::authorize_key(ctx, skip_queue).await
}

/// Grant the start that waits in the hub's pool for `space` to the
/// machine `machine` names, else the one the hub's placement picks, which
/// starts its agent at once.
async fn grant_pooled<C: Prints<Granted>>(
    ctx: &CommandContext<C>,
    space: PooledEntry,
    machine: Option<MachineSelector>,
) -> Result<i32> {
    let selector = SpaceSelector::id(&space.id);
    let answer = queue::grant_pooled(&ctx.paths, selector, machine).await?;
    let granted = Granted {
        machine: (answer.granted_to).unwrap_or_else(|| answer.space.machine.to_string()),
        space: space.id,
        number: space.number,
        name: space.name,
    };
    let message = format!(
        "Starting space {} {} on machine {}",
        Selector::from(granted.number),
        granted.name,
        granted.machine
    );
    ctx.emit(&message, granted)?;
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

/// Claim the CI job that waits in the hub's pool for `space` for this
/// machine and start it, which no other `machine` can be asked to.
async fn start_pooled_job<C: Prints<QueueEntry>>(
    ctx: &CommandContext<C>,
    space: PooledEntry,
    machine: Option<MachineSelector>,
) -> Result<i32> {
    ensure!(
        matches!(machine, None | Some(MachineSelector::This)),
        "{} is a CI job, which starts only on this machine",
        space.name
    );
    let entry = queue::start_pooled(&ctx.paths, space.id.clone()).await?;
    let message = format!(
        "Starting {} from the hub's pool on this machine",
        entry.name
    );
    ctx.emit(&message, entry)?;
    Ok(0)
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
        Selector::from(space.number),
        space.name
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
