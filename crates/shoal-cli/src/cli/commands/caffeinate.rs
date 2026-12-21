use anyhow::Result;
use shoal_protocol::{
    caffeine::{Caffeine, CaffeineEnd, KeepAwakeState},
    hub::MachineSelector,
    keep_awake::KeepAwake,
};

use super::{pause::which, sleep::deadline};
use crate::{
    cli::{
        args::sessions::CaffeinateArgs,
        context::{CommandContext, Context},
        leaf::{Effect, LeafCommand},
        output::Style,
        ui,
    },
    client::caffeine as client,
    time::UnixTime,
};

const PICKED: [KeepAwake; 5] = [
    KeepAwake::Always,
    KeepAwake::Work,
    KeepAwake::Finish,
    KeepAwake::Handover,
    KeepAwake::Off,
];

impl LeafCommand for CaffeinateArgs {
    const PATH: &'static [&'static str] = &["caffeinate"];
    const EFFECT: Effect = Effect::Action;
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
    let ends = deadline(lasts.after, lasts.until, UnixTime::now())
        .map_or(CaffeineEnd::NextWake, CaffeineEnd::At);
    let caffeine = client::caffeinate(&ctx.paths, machine.clone(), level, ends).await?;
    let message = caffeinated_message(&caffeine, machine.as_deref());
    ctx.emit_styled(Style::Success, &message, caffeine)?;
    Ok(0)
}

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

fn level_label(level: KeepAwake, state: &KeepAwakeState) -> String {
    let mut marks = Vec::new();
    if level == state.in_effect() {
        marks.push(match state.caffeine {
            Some(caffeine) => format!("in effect {}", ends(caffeine.ends)),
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

fn does(level: KeepAwake) -> &'static str {
    match level {
        KeepAwake::Always => "stays awake whatever agents do",
        KeepAwake::Work => "stays awake while agents work or wait on watched PRs",
        KeepAwake::Finish => "once you walk away, lets running turns end, then sleeps",
        KeepAwake::Handover => "once you walk away, hands work to other machines, then sleeps",
        KeepAwake::Off => "sleeps as usual",
    }
}

fn ends(ends: CaffeineEnd) -> String {
    match ends {
        CaffeineEnd::At(until) => format!("until {}", until.local_minutes()),
        CaffeineEnd::NextWake => "until it next wakes".to_owned(),
    }
}

fn caffeinated_message(caffeine: &Caffeine, machine: Option<&str>) -> String {
    format!(
        "Caffeinated {}: keep_awake is {} {}, whatever the config says",
        which(machine),
        caffeine.level,
        ends(caffeine.ends)
    )
}

pub(in crate::cli::commands) fn keep_awake_line(state: &KeepAwakeState) -> String {
    match state.caffeine {
        None => format!("Keep awake: {}, from the config", state.configured),
        Some(caffeine) => format!(
            "Keep awake: {} {}, from shoal caffeinate since {} (the config says {})",
            caffeine.level,
            ends(caffeine.ends),
            caffeine.since.local_minutes(),
            state.configured
        ),
    }
}

#[cfg(test)]
mod tests;
