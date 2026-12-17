use crate::cli::args::resources::{AcquireHoldArgs, LeasesArgs, ReleaseHoldArgs};
use crate::cli::context::CommandContext;
use crate::cli::leaf::{Effect, LeafCommand};
use crate::cli::ui::Acting;
use crate::client::output::leases::{HoldAcquired, ThreadHeld};
use anyhow::{Result, ensure};
use shoal_protocol::reach::Question;

use super::acquisition::Finish;
use crate::client::leases;
use crate::client::output::acquisition::Released;
use crate::{
    cli::{
        args::SpaceFilter,
        context::{Context, optional},
        output::{Palette, Style},
        ui,
    },
    model::{HoldPlacer, SpaceHold},
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::ThreadNumber;

/// Exit 2 means a pending or denied approval: a scoped process that holds its
/// own space asks first.
impl LeafCommand for AcquireHoldArgs {
    const PATH: &'static [&'static str] = &["acquire", "hold"];
    const EFFECT: Effect = Effect::Action;
    type Output = HoldAcquired;
}

impl LeafCommand for ReleaseHoldArgs {
    const PATH: &'static [&'static str] = &["release", "hold"];
    const EFFECT: Effect = Effect::Action;
    type Output = Released;
}

pub(super) async fn acquire(
    ctx: &CommandContext<AcquireHoldArgs>,
    space: SpaceSelector,
    name: String,
    reason: Option<String>,
) -> Result<i32> {
    let outcome = leases::acquire_hold(space, name, reason)
        .send(&ctx.paths)
        .await?;
    outcome.finish(
        ctx,
        |hold| {
            ctx.emit(
                &format!(
                    "Hold acquired: {}{}",
                    hold.name,
                    optional(hold.reason.as_deref(), |r| format!(" ({r})"))
                ),
                hold,
            )
        },
        std::convert::identity,
    )
}

/// The thread `thread` a hold command names, refused beside a selected
/// space: the thread's selector names its space, as `s3/t2` does.
pub(super) fn thread_alone(
    space: Option<&SpaceSelector>,
    thread: ThreadNumber,
) -> Result<ThreadNumber> {
    ensure!(
        space.is_none(),
        "--space, --pr and --issue select a space's own hold; name the thread with its \
         space instead, as s3/t2 does, and drop the space selection"
    );
    Ok(thread)
}

/// Keep `thread` whatever its holders, as the caller's hold.
pub(super) async fn hold_thread(
    ctx: &CommandContext<AcquireHoldArgs>,
    thread: ThreadNumber,
    reason: Option<String>,
) -> Result<i32> {
    let held = crate::client::threads::hold(&ctx.paths, thread, reason).await?;
    let text = format!("{} kept until you release it", held.number.thread());
    let held = ThreadHeld {
        thread: held.number,
        holds: held.holds,
    };
    ctx.emit_styled(Style::Success, &text, HoldAcquired::ThreadHeld(held))?;
    Ok(0)
}

/// Release the caller's hold on `thread`.
pub(super) async fn release_thread(
    ctx: &CommandContext<ReleaseHoldArgs>,
    thread: ThreadNumber,
) -> Result<i32> {
    let released = crate::client::threads::release(&ctx.paths, thread).await?;
    let text = format!("Released your hold on {}", released.number.thread());
    ctx.emit_styled(Style::Success, &text, Released { released: true })?;
    Ok(0)
}

pub(super) async fn release(
    ctx: &CommandContext<ReleaseHoldArgs>,
    space: SpaceSelector,
    name: Option<String>,
) -> Result<i32> {
    let name = match name {
        Some(name) => name,
        None => pick(ctx, &space).await?,
    };
    leases::release_hold(space, name).send(&ctx.paths).await?;
    ctx.emit_styled(Style::Success, "Hold released", Released { released: true })?;
    Ok(0)
}

pub(super) async fn list(ctx: &CommandContext<LeasesArgs>, filter: SpaceFilter) -> Result<i32> {
    let Some(space) = ui::select_space_filter(ctx, filter, &listing()).await? else {
        let spaces = crate::client::spaces::list(&ctx.paths, Question::Control).await?;
        ctx.show_leases(spaces.0, |spaces| {
            for space in spaces {
                outln!(
                    "{}",
                    Palette::stdout(ctx.json).paint(Style::Heading, &space.name)
                );
                render(&space.holds);
            }
        })?;
        return Ok(0);
    };
    let holds = leases::holds(space).send(&ctx.paths).await?;
    ctx.show_leases(holds, |holds| render(holds))?;
    Ok(0)
}

async fn pick(ctx: &Context, space: &SpaceSelector) -> Result<String> {
    let holds = leases::holds(space.clone()).send(&ctx.paths).await?;
    ensure!(!holds.is_empty(), "no holds on this space");
    let entries = holds
        .into_iter()
        .map(|hold| {
            let label = format!(
                "{}{}",
                hold.name,
                optional(hold.reason.as_deref(), |r| format!(" ({r})"))
            );
            (hold.name, label)
        })
        .collect();
    ui::require_argument(ctx, "hold", "name")?;
    ui::pick(ctx, "Hold> ", entries)
}

pub(in crate::cli::commands) fn losses(holds: &[SpaceHold]) -> Vec<String> {
    if holds.is_empty() {
        return Vec::new();
    }
    let lines = (holds.iter()).map(|hold| {
        format!(
            "  {}{}",
            hold.name,
            optional(hold.reason.as_deref(), |r| format!(" ({r})"))
        )
    });
    std::iter::once("Holds:".to_owned()).chain(lines).collect()
}

fn render(holds: &[SpaceHold]) {
    if holds.is_empty() {
        outln!("No holds");
    }
    for hold in holds {
        outln!(
            "  {}{}{}",
            hold.name,
            optional(hold.reason.as_deref(), |r| format!(" ({r})")),
            match hold.placed_by {
                HoldPlacer::Agent => " [placed by an agent]",
                HoldPlacer::User => "",
            }
        );
    }
}

pub(super) fn listing() -> Acting {
    Acting::request(crate::client::leases::holds)
}

#[cfg(test)]
mod tests;
