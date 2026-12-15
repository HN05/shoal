use crate::cli::args::coordination::SleepArgs;
use crate::cli::{
    context::Context,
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
use shoal_protocol::sleep::{Slept, WakeTimer};

impl LeafCommand for SleepArgs {
    const PATH: &'static [&'static str] = &["sleep"];
    const EFFECT: Effect = Effect::Action;
    type Output = shoal_protocol::sleep::Slept;
}

pub(super) async fn run(ctx: Context, args: SleepArgs) -> Result<i32> {
    let ctx = ctx.typed(&args);
    let sleep = mode(&args);
    let timer = timer(&args.timer, &args.message, UnixTime::now());
    let space = ui::given_space(&ctx, args.space, args.by_item).await?;
    let sleeping = sleeping();
    let space = ui::select_space(&ctx, space, Fallback::Picker(&sleeping)).await?;
    let slept = sleep::set(space, sleep, timer, args.interrupt)
        .send(&ctx.paths)
        .await?;
    ctx.show(slept, |slept| outln!("{}", summary(slept)))?;
    Ok(0)
}

fn mode(args: &SleepArgs) -> Option<Sleep> {
    if args.undo {
        None
    } else if args.manual {
        Some(Sleep::Manual)
    } else if args.after_each_turn {
        Some(Sleep::Permanent)
    } else {
        Some(Sleep::Turn)
    }
}

fn timer(args: &SleepTimerArgs, message: &[String], now: UnixTime) -> Option<WakeTimer> {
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
    let target = shoal_selectors::Selector::from(slept.number);
    let sleep = match (slept.sleep, slept.idle_wake_minutes) {
        (Some(Sleep::Turn), _) => {
            format!(
                "{space}: the agent sleeps from the end of its turn until its next turn starts."
            )
        }
        (Some(Sleep::Manual), _) => {
            format!("{space}: Shoal queues updates until shoal sleep {target} --undo.")
        }
        (Some(Sleep::Permanent), _) => {
            format!("{space}: the agent sleeps after every turn until shoal sleep {target} --undo.")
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
    Acting::request(|space| sleep::set(space, None, None, false))
}

#[cfg(test)]
mod tests;
