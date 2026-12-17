use anyhow::{Result, ensure};
use shoal_selectors::Selector;

use super::selection::{self, Waiting};
use crate::client::output::queue::Granted;
use crate::client::queue;
use crate::{
    cli::{
        context::{CommandContext, Context},
        leaf::Prints,
        ui,
    },
    model::{HeldBy, MachineEntry, QueueEntry},
    state::QueueKind,
};
use shoal_protocol::{
    hub::MachineSelector,
    model::{PooledEntry, QueueTarget},
    space_names::SpaceSelector,
};

#[derive(Debug, Clone, Default)]
pub(super) struct Starting {
    pub attach: bool,
    /// The machine a pooled start or CI job goes to, else the hub's
    /// placement picks.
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
    let entry = ui::current_space_text(ctx, entry).await?;
    if entry.is_none() {
        ensure_no_machine(&starting)?;
    }
    let offered = |waiting: &Waiting| match waiting {
        Waiting::Entry(listed) => !attach || super::attach::offered(listed),
        Waiting::Pooled(_) => false,
    };
    let target = selection::target(ctx, entry, "Start> ", offered).await?;
    start_target(ctx, target, starting).await
}

/// Start `target` now, regardless of the limits, as `starting` says.
pub(super) async fn start_target<C: Prints<QueueEntry> + Prints<Granted>>(
    ctx: &CommandContext<C>,
    target: QueueTarget,
    starting: Starting,
) -> Result<i32> {
    require_scope_token(ctx)?;
    let listed = match target {
        QueueTarget::Pooled(pooled) => {
            ensure!(
                !starting.attach,
                "--attach applies to an entry of a machine's queue"
            );
            authorize_elsewhere(ctx).await?;
            return grant_pooled(ctx, pooled, starting.machine).await;
        }
        QueueTarget::Entry(listed) => *listed,
    };
    ensure_no_machine(&starting)?;
    let machine = listed.elsewhere().map(|machine| machine.id.clone());
    if machine.is_some() {
        authorize_elsewhere(ctx).await?;
    }
    if starting.attach {
        super::attach::require_session(&listed)?;
    }
    let id = listed.entry.id.to_string();
    let entry = queue::start(&ctx.paths, id, machine).await?;
    ctx.emit(&started_text(&entry), entry.clone())?;
    if starting.attach {
        return super::attach::started(ctx, &entry, &listed).await;
    }
    Ok(0)
}

fn ensure_no_machine(starting: &Starting) -> Result<()> {
    ensure!(
        starting.machine.is_none(),
        "--machine applies to a start or CI job that waits in the hub's pool"
    );
    Ok(())
}

/// What `shoal queue start` says of `entry`, which stays queued where it
/// waits for its seed build, which the start runs instead.
fn started_text(entry: &QueueEntry) -> String {
    let name = &entry.name;
    match entry.held_by() {
        Some(HeldBy::SeedBuild) => format!(
            "{name} waits for its seed build, which starts now unless it runs already; {name} stays queued until the build publishes its snapshot"
        ),
        _ => format!("Starting {name} from the agent queue"),
    }
}

/// Have the command carry an approval of its start ahead of the queue
/// where the hub or another machine decides the start. Neither asks this
/// space's coordinator, so this machine asks before they check the scope.
/// This machine's daemon asks for its own entries after their scope check.
async fn authorize_elsewhere(ctx: &Context) -> Result<()> {
    let skip_queue = crate::config::permissions::PermissionKey::SkipQueue;
    crate::cli::commands::authorization::authorize_key(ctx, skip_queue).await
}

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

pub(super) async fn cancel<C: Prints<QueueEntry> + Prints<PooledEntry>>(
    ctx: &CommandContext<C>,
    entry: Option<String>,
) -> Result<i32> {
    require_scope_token(ctx)?;
    let entry = ui::current_space_text(ctx, entry).await?;
    let target = selection::target(ctx, entry, "Cancel> ", |_| true).await?;
    cancel_target(ctx, target).await
}

pub(super) async fn cancel_target<C: Prints<QueueEntry> + Prints<PooledEntry>>(
    ctx: &CommandContext<C>,
    target: QueueTarget,
) -> Result<i32> {
    require_scope_token(ctx)?;
    match target {
        QueueTarget::Entry(listed) => remove(ctx, *listed).await,
        QueueTarget::Pooled(space) => cancel_pooled(ctx, space).await,
    }
}

/// A restore's agent stays stopped.
async fn remove<C: Prints<QueueEntry>>(
    ctx: &CommandContext<C>,
    listed: MachineEntry,
) -> Result<i32> {
    let machine = listed.elsewhere().map(|machine| machine.id.clone());
    let entry = queue::remove(&ctx.paths, listed.entry.id.to_string(), machine).await?;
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

#[cfg(test)]
mod tests;
