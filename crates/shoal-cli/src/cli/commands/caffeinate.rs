//! `shoal caffeinate`.
use anyhow::Result;
use shoal_protocol::{
    caffeine::{Caffeine, KeepAwakeState},
    hub::MachineSelector,
    keep_awake::KeepAwake,
};

use super::{pause::which, sleep::deadline};
use crate::{
    cli::{
        args::sessions::CaffeinateArgs,
        context::{CommandContext, Context},
        leaf::LeafCommand,
        output::Style,
        ui,
    },
    client::caffeine as client,
    time::UnixTime,
};

/// The levels the picker offers, from the most awake.
const PICKED: [KeepAwake; 4] = [
    KeepAwake::On,
    KeepAwake::Finish,
    KeepAwake::Handover,
    KeepAwake::Off,
];

impl LeafCommand for CaffeinateArgs {
    const PATH: &'static [&'static str] = &["caffeinate"];
    type Output = Caffeine;
}

pub(super) async fn run(ctx: &CommandContext<CaffeinateArgs>, args: CaffeinateArgs) -> Result<i32> {
    let CaffeinateArgs {
        level,
        machine,
        lasts,
    } = args;
    let machine = machine.and_then(MachineSelector::named);
    let level = match level {
        Some(level) => level,
        None => pick_level(ctx, machine.clone()).await?,
    };
    let until = deadline(lasts.after, lasts.until, UnixTime::now());
    let caffeine = client::caffeinate(&ctx.paths, machine.clone(), level, until).await?;
    let message = caffeinated_message(&caffeine, machine.as_deref());
    ctx.emit_styled(Style::Success, &message, caffeine)?;
    Ok(0)
}

/// The level to put in effect, picked with the one in effect and the
/// config's marked.
async fn pick_level(ctx: &Context, machine: Option<String>) -> Result<KeepAwake> {
    ui::require_argument(ctx, "keep_awake level", "level")?;
    let state = client::keep_awake(&ctx.paths, machine).await?;
    let labels: Vec<String> = (PICKED.iter())
        .map(|level| level_label(*level, &state))
        .collect();
    let choices: Vec<(KeepAwake, &str)> = (PICKED.iter().copied())
        .zip(labels.iter().map(String::as_str))
        .collect();
    ui::pick_choice(ctx, "Keep awake> ", &choices)
}

/// A picker row: the level, what it does, and whether it is in effect or
/// the config's.
fn level_label(level: KeepAwake, state: &KeepAwakeState) -> String {
    let mut marks = Vec::new();
    if level == state.in_effect() {
        marks.push(match state.caffeine {
            Some(caffeine) => format!("in effect {}", ends(caffeine.until)),
            None => "in effect".to_owned(),
        });
    }
    if level == state.configured {
        marks.push("keep_awake".to_owned());
    }
    let marks = match marks.is_empty() {
        true => String::new(),
        false => format!("  ({})", marks.join(", ")),
    };
    format!("{:<10}{}{marks}", level.as_str(), does(level))
}

/// What the machine does under `level`.
fn does(level: KeepAwake) -> &'static str {
    match level {
        KeepAwake::On => "stays awake while agents have work",
        KeepAwake::Finish => "once you walk away, lets running turns end, then sleeps",
        KeepAwake::Handover => "once you walk away, hands work to other machines, then sleeps",
        KeepAwake::Off => "sleeps as usual",
    }
}

/// When a caffeine ends, `until` a time or else at the next wake.
fn ends(until: Option<UnixTime>) -> String {
    match until {
        Some(until) => format!("until {}", until.local_minutes()),
        None => "until it next wakes".to_owned(),
    }
}

fn caffeinated_message(caffeine: &Caffeine, machine: Option<&str>) -> String {
    format!(
        "Caffeinated {}: keep_awake is {} {}, whatever the config says",
        which(machine),
        caffeine.level,
        ends(caffeine.until)
    )
}

/// The `keep_awake` level in effect and what sets it, as `shoal status`
/// shows it.
pub(in crate::cli::commands) fn keep_awake_line(state: &KeepAwakeState) -> String {
    match state.caffeine {
        None => format!("Keep awake: {}, from the config", state.configured),
        Some(caffeine) => format!(
            "Keep awake: {} {}, from shoal caffeinate since {} (the config says {})",
            caffeine.level,
            ends(caffeine.until),
            caffeine.since.local_minutes(),
            state.configured
        ),
    }
}

#[cfg(test)]
mod tests;
