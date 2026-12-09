//! Print the waits a copy of a machine's store recorded, and a replay of
//! that work through the queue's ranking and admission under each schedule
//! asked for. `scripts/replay_queue.py` copies the store and runs it.
use std::{collections::BTreeMap, path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use shoal_agents::queue::replay::{self, Report, Waits, recording};
use shoal_core::config::machine::Schedule;

/// What the command line asks for.
struct Options {
    store: PathBuf,
    /// The bytes below the warning threshold the machine's work may use.
    memory: u64,
    /// How far before the latest recorded start the replay begins.
    window: Duration,
    schedules: Vec<Schedule>,
    json: bool,
}

/// What the replay printed as JSON.
#[derive(Serialize)]
struct Printed {
    recorded: Waits,
    /// The waits left out of the replay, whose run the store lost.
    left_out: usize,
    replays: BTreeMap<String, Report>,
}

fn main() -> Result<()> {
    let options = options(std::env::args().skip(1))?;
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY;
    let db = Connection::open_with_flags(&options.store, flags)
        .with_context(|| format!("open {}", options.store.display()))?;
    let recorded = recording::read(&db, options.window)?;
    let waits = Waits::recorded(&recorded.waits);
    let (recording, left_out) = recording::recording(recorded, options.memory);
    let replays = (options.schedules.iter())
        .map(|schedule| {
            let report = replay::replay(&recording, *schedule, replay::HORIZON);
            (schedule.to_string(), report)
        })
        .collect();
    let printed = Printed {
        recorded: waits,
        left_out,
        replays,
    };
    match options.json {
        true => shoal_core::outln!("{}", serde_json::to_string_pretty(&printed)?),
        false => shoal_core::out!("{}", text(&printed)),
    }
    Ok(())
}

/// `printed` for people to read.
fn text(printed: &Printed) -> String {
    let mut text = format!("Recorded waits\n{}", printed.recorded.render());
    if printed.left_out > 0 {
        text += &format!("\nLeft out of the replay: {} waits\n", printed.left_out);
    }
    for (schedule, report) in &printed.replays {
        text += &format!("\nReplay with {schedule}\n{}", report.render());
    }
    text
}

/// The options `args` give.
fn options(mut args: impl Iterator<Item = String>) -> Result<Options> {
    let mut store = None;
    let mut memory = None;
    let mut hours = 24;
    let mut schedules = Vec::new();
    let mut json = false;
    while let Some(arg) = args.next() {
        let mut value = || args.next().with_context(|| format!("{arg} takes a value"));
        match arg.as_str() {
            "--store" => store = Some(PathBuf::from(value()?)),
            "--memory-gib" => memory = Some(value()?.parse::<u64>()? << 30),
            "--hours" => hours = value()?.parse()?,
            "--schedule" => schedules.push(serde_json::from_value(value()?.into())?),
            "--json" => json = true,
            other => bail!("unknown option {other}"),
        }
    }
    if schedules.is_empty() {
        schedules.push(Schedule::default());
    }
    Ok(Options {
        store: store.context("--store names the copy of the store")?,
        memory: memory.context("--memory-gib gives the memory the machine's work may use")?,
        window: Duration::from_secs(hours * 3600),
        schedules,
        json,
    })
}
