use anyhow::{Result, ensure};
use shoal_selectors::Selector;
use tokio::sync::OnceCell;

use super::following;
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
    state::{QueueKind, QueueState},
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

/// Start `target` now, regardless of the limits, as `starting` says, where
/// its work waits once the start reaches it.
pub(super) async fn start_target<C: Prints<QueueEntry> + Prints<Granted>>(
    ctx: &CommandContext<C>,
    target: QueueTarget,
    starting: Starting,
) -> Result<i32> {
    require_scope_token(ctx)?;
    let starts = Start {
        ctx,
        starting,
        authorized: OnceCell::new(),
    };
    match following::start(&starts, target).await? {
        Started::Pooled(granted) => {
            ctx.emit(&granted_text(&granted), granted)?;
            Ok(0)
        }
        Started::Entry { entry, listed } => {
            ctx.emit(&started_text(&entry), (*entry).clone())?;
            if starts.starting.attach {
                return super::attach::started(ctx, &entry, &listed).await;
            }
            Ok(0)
        }
    }
}

struct Start<'a> {
    ctx: &'a Context,
    starting: Starting,
    /// Asked once, though the start follows its work to another machine
    /// or the pool.
    authorized: OnceCell<()>,
}

enum Started {
    Entry {
        entry: Box<QueueEntry>,
        listed: Box<MachineEntry>,
    },
    Pooled(Granted),
}

impl following::Starts for Start<'_> {
    type Started = Started;

    async fn start(&self, target: &QueueTarget) -> Result<Started> {
        let (ctx, starting) = (self.ctx, &self.starting);
        let listed = match target {
            QueueTarget::Pooled(pooled) => {
                ensure!(
                    !starting.attach,
                    "--attach applies to an entry of a machine's queue"
                );
                self.authorize_elsewhere().await?;
                let granted = grant_pooled(ctx, pooled.clone(), starting.machine.clone());
                return Ok(Started::Pooled(granted.await?));
            }
            QueueTarget::Entry(listed) => listed,
        };
        ensure_no_machine(starting)?;
        let machine = listed.elsewhere().map(|machine| machine.id.clone());
        if machine.is_some() {
            self.authorize_elsewhere().await?;
        }
        if starting.attach {
            super::attach::require_session(listed)?;
        }
        let id = listed.entry.id.to_string();
        let entry = Box::new(queue::start(&ctx.paths, id, machine).await?);
        let listed = listed.clone();
        Ok(Started::Entry { entry, listed })
    }

    async fn work(&self, target: &QueueTarget) -> Option<SpaceSelector> {
        match target {
            QueueTarget::Pooled(pooled) => Some(SpaceSelector::Number(pooled.number)),
            QueueTarget::Entry(listed) => {
                let space = listed.entry.space_id.as_ref()?;
                Some(crate::client::spaces::shown(&self.ctx.paths, space).await)
            }
        }
    }

    async fn resolve(&self, work: &SpaceSelector) -> Result<QueueTarget> {
        queue::target(&self.ctx.paths, work.to_string()).await
    }

    fn unfit(&self, target: &QueueTarget) -> Option<&'static str> {
        match target {
            QueueTarget::Pooled(_) if self.starting.attach => Some("--attach"),
            QueueTarget::Entry(_) if self.starting.machine.is_some() => Some("--machine"),
            QueueTarget::Pooled(_) | QueueTarget::Entry(_) => None,
        }
    }
}

impl Start<'_> {
    async fn authorize_elsewhere(&self) -> Result<()> {
        (self.authorized)
            .get_or_try_init(|| authorize_elsewhere(self.ctx))
            .await?;
        Ok(())
    }
}

fn granted_text(granted: &Granted) -> String {
    format!(
        "Starting space {} {} on machine {}",
        Selector::from(granted.number),
        granted.name,
        granted.machine
    )
}

fn ensure_no_machine(starting: &Starting) -> Result<()> {
    ensure!(
        starting.machine.is_none(),
        "--machine applies to a start or CI job that waits in the hub's pool"
    );
    Ok(())
}

/// What `shoal queue start` says of `entry`, which stays queued while its
/// workspace is set up, or where it waits for its seed build, which the
/// start runs instead.
fn started_text(entry: &QueueEntry) -> String {
    let name = &entry.name;
    match entry.held_by() {
        Some(HeldBy::Warming { caches, .. }) => format!(
            "{name} waits for the warming of {}, which starts now unless it runs already; {name} stays queued until the warming ends",
            caches.join(", ")
        ),
        _ if entry.state == QueueState::Queued => {
            format!("{name} starts once its setup ends, whatever else is queued")
        }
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

async fn grant_pooled(
    ctx: &Context,
    space: PooledEntry,
    machine: Option<MachineSelector>,
) -> Result<Granted> {
    let selector = SpaceSelector::id(&space.id);
    let answer = queue::grant_pooled(&ctx.paths, selector, machine).await?;
    Ok(Granted {
        machine: (answer.granted_to).unwrap_or_else(|| answer.space.machine.to_string()),
        space: space.id,
        number: space.number,
        name: space.name,
    })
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
