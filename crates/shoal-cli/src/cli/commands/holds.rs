use crate::cli::args::resources::{AcquireArgs, ReleaseArgs};
use crate::cli::{context::CommandContext, output::Style};
use crate::client::output::{acquisition::Released, leases::ThreadHeld};
use anyhow::Result;
use shoal_protocol::threads::ThreadNumber;

/// Keep the thread whatever its holders, as the caller's hold.
pub(super) async fn acquire(
    ctx: &CommandContext<AcquireArgs>,
    thread: ThreadNumber,
    reason: Option<String>,
) -> Result<i32> {
    let held = crate::client::threads::hold(&ctx.paths, thread, reason).await?;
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
    ctx: &CommandContext<ReleaseArgs>,
    thread: ThreadNumber,
) -> Result<i32> {
    let released = crate::client::threads::release(&ctx.paths, thread).await?;
    let text = format!("Released your hold on {}", released.number.thread());
    ctx.emit_styled(Style::Success, &text, Released { released: true })?;
    Ok(0)
}
