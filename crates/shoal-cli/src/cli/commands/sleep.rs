use crate::cli::args::coordination::SleepArgs;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use anyhow::Result;

use crate::{
    cli::{
        args::coordination::SleepTimerArgs,
        ui::{self, Acting, Fallback},
    },
    client::sleep,
    state::Sleep,
    time::UnixTime,
};
use shoal_core::{span::Span, triggers::timer::ClockTime};
use shoal_protocol::{
    sleep::{Slept, WakeTimer},
    space_names::SpaceSelector,
};

impl LeafCommand for SleepArgs {
    const PATH: &'static [&'static str] = &["sleep"];
    const EFFECT: Effect = Effect::Action;
    type Output = shoal_protocol::sleep::Slept;
}

pub(super) async fn run(
    ctx: &CommandContext<SleepArgs>,
    space: Option<SpaceSelector>,
    sleep: Option<Sleep>,
    timer: Option<WakeTimer>,
) -> Result<i32> {
    let sleeping = sleeping();
    let space = ui::select_space(ctx, space, Fallback::Picker(&sleeping)).await?;
    let slept = sleep::set(space, sleep, timer).send(&ctx.paths).await?;
    ctx.show(slept, |slept| outln!("{}", summary(slept)))?;
    Ok(0)
}

pub(super) fn timer(args: &SleepTimerArgs, message: &[String], now: UnixTime) -> Option<WakeTimer> {
    let at = deadline(args.after, args.until, now)?;
    let message = Some(message.join(" ")).filter(|message| !message.is_empty());
    Some(WakeTimer { at, message })
}

/// The time `after` from `now`, or else when the local clock next shows
/// `until`.
pub(super) fn deadline(
    after: Option<Span>,
    until: Option<ClockTime>,
    now: UnixTime,
) -> Option<UnixTime> {
    match (after, until) {
        (Some(after), _) => Some(now + after.duration()),
        (None, Some(until)) => Some(until.next_local(now)),
        (None, None) => None,
    }
}

fn summary(slept: &Slept) -> String {
    let space = &slept.space;
    let sleep = match (slept.sleep, slept.idle_wake_minutes) {
        (Some(Sleep::Turn), _) => {
            format!(
                "{space}: the agent sleeps from the end of its turn until its next turn starts."
            )
        }
        (Some(Sleep::Manual), _) => {
            format!("{space}: Shoal queues updates until shoal sleep --undo.")
        }
        (Some(Sleep::Permanent), _) => {
            format!("{space}: the agent sleeps after every turn until shoal sleep --undo.")
        }
        (None, Some(minutes)) => {
            format!("{space}: awake; Shoal wakes the agent after {minutes} idle minutes.")
        }
        (None, None) => format!("{space}: awake."),
    };
    match slept.wake_at {
        Some(at) => format!("{sleep} Its timer fires at {}.", at.local_minutes()),
        None => sleep,
    }
}

/// How it sleeps decides nothing of which spaces it reaches.
pub(super) fn sleeping() -> Acting {
    Acting::request(|space| sleep::set(space, None, None))
}

#[cfg(test)]
mod tests;
