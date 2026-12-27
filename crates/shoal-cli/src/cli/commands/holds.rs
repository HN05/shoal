use crate::cli::args::resources::{AcquireHoldArgs, ReleaseHoldArgs};
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
    output::Style,
};
use crate::client::output::{acquisition::Released, leases::ThreadHeld};
use anyhow::{Result, ensure};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for AcquireHoldArgs {
    const PATH: &'static [&'static str] = &["acquire", "hold"];
    const EFFECT: Effect = Effect::Action;
    type Output = ThreadHeld;
}

impl LeafCommand for ReleaseHoldArgs {
    const PATH: &'static [&'static str] = &["release", "hold"];
    const EFFECT: Effect = Effect::Action;
    type Output = Released;
}

/// Refuses a selected space beside the thread, whose selector names its space,
/// as `s3/t2` does.
fn ensure_thread_alone(space: Option<&SpaceSelector>) -> Result<()> {
    ensure!(
        space.is_none(),
        "a hold keeps a thread, not a space; name the thread with its space, as s3/t2 does, and \
         drop --space, --pr and --issue"
    );
    Ok(())
}

/// Keep the thread whatever its holders, as the caller's hold.
pub(super) async fn acquire(
    ctx: &CommandContext<AcquireHoldArgs>,
    args: AcquireHoldArgs,
    space: Option<&SpaceSelector>,
) -> Result<i32> {
    ensure_thread_alone(space)?;
    let held = crate::client::threads::hold(&ctx.paths, args.thread, args.reason).await?;
    let text = format!("{} kept until you release it", held.number.thread());
    let held = ThreadHeld {
        thread: held.number,
        holds: held.holds,
    };
    ctx.emit_styled(Style::Success, &text, held)?;
    Ok(0)
}

/// Release the caller's hold on the thread.
pub(super) async fn release(
    ctx: &CommandContext<ReleaseHoldArgs>,
    args: ReleaseHoldArgs,
    space: Option<&SpaceSelector>,
) -> Result<i32> {
    ensure_thread_alone(space)?;
    let released = crate::client::threads::release(&ctx.paths, args.thread).await?;
    let text = format!("Released your hold on {}", released.number.thread());
    ctx.emit_styled(Style::Success, &text, Released { released: true })?;
    Ok(0)
}

#[cfg(test)]
mod tests;
