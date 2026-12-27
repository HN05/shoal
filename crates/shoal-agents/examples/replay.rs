//! Print the waits a copy of a machine's store recorded, and a replay of
//! that work through the queue's ranking and admission.
//! `scripts/replay_queue.py` copies the store and runs it.
use std::{path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use shoal_agents::queue::replay::{
    self, Cpu, Estimates, Fidelity, Memory, Policy, Reaction, Recording, Report, Scorecard, Swap,
    Waits, recording,
};
use shoal_core::config::overload::Load;

/// The schemas whose records the recording reads.
const RECORDED: shoal_store::Schemas = &[&shoal_daemon_base::SCHEMA, &shoal_agents::SCHEMA];

/// What the command line asks for.
struct Options {
    store: PathBuf,
    memory: Memory,
    cpu: Cpu,
    load: Load,
    estimates: Estimates,
    /// How far before the latest recorded start the replay begins.
    window: Duration,
    policies: Vec<Policy>,
    reaction: Reaction,
    /// Whether each run's memory rises evenly over a step of its curve.
    ramped: bool,
    /// Whether a command follows the work of its space before it.
    follow: bool,
    /// Whether to leave out the runs larger than the critical memory.
    fitting: bool,
    json: bool,
}

/// What the replay printed as JSON.
#[derive(Serialize)]
struct Printed {
    policy: Policy,
    recorded: Waits,
    without_waits: recording::WithoutWaits,
    left_out: recording::LeftOut,
    /// The runs left out for holding more than the critical memory alone.
    larger: usize,
    estimates: Estimates,
    /// The replay's figures that say whether a policy serves the user.
    scorecard: Scorecard,
    replay: Report,
    /// How the replay compares with what the machine recorded.
    fidelity: Fidelity,
}

fn main() -> Result<()> {
    let options = options(std::env::args().skip(1))?;
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY;
    let db = Connection::open_with_flags(&options.store, flags)
        .with_context(|| format!("open {}", options.store.display()))?;
    let db = shoal_store::test_support::read_with(&db, RECORDED)?;
    let recorded = recording::read(&db, options.window)?;
    let waits = Waits::recorded(&recorded.waits);
    let without_waits = recorded.without_waits();
    let (recording, left_out) = recording::recording(recorded, options.memory, options.cpu);
    let mut recording = Recording {
        load: options.load,
        reaction: options.reaction,
        ..recording
    };
    if options.ramped {
        recording.ramp_growth();
    }
    let larger = if options.fitting {
        recording.leave_out_larger()
    } else {
        0
    };
    if options.follow {
        recording::follow_spaces(&mut recording.arrivals);
    }
    let printed = options.policies.iter().map(|&policy| {
        let recording = Recording {
            policy,
            ..recording.clone()
        };
        let replayed = replay::replay(&recording, replay::HORIZON, options.estimates);
        let fidelity = Fidelity::of(&recording, &replayed);
        Printed {
            policy,
            recorded: waits.clone(),
            without_waits,
            left_out,
            larger,
            estimates: options.estimates,
            scorecard: Scorecard::of(&replayed),
            replay: replayed,
            fidelity,
        }
    });
    let printed: Vec<Printed> = printed.collect();
    match (options.json, printed.as_slice()) {
        (true, [printed]) => shoal_core::outln!("{}", serde_json::to_string_pretty(printed)?),
        (true, printed) => shoal_core::outln!("{}", serde_json::to_string_pretty(printed)?),
        (false, printed) => {
            for printed in printed {
                shoal_core::out!("{}", text(printed));
            }
        }
    }
    Ok(())
}

/// `printed` for people to read.
fn text(printed: &Printed) -> String {
    let mut text = format!("Recorded waits\n{}", printed.recorded.render());
    let without_waits = printed.without_waits.render();
    if !without_waits.is_empty() {
        text += &format!("\n{without_waits}");
    }
    let left_out = printed.left_out;
    if left_out.lost > 0 {
        text += &format!("\nLeft out, their runs lost: {} waits\n", left_out.lost);
    }
    if left_out.stopped > 0 {
        text += &format!("Left out, stopped by Shoal: {} waits\n", left_out.stopped);
    }
    if printed.larger > 0 {
        text += &format!(
            "Left out, larger than the critical memory: {} runs\n",
            printed.larger
        );
    }
    let estimates = match printed.estimates {
        Estimates::Recorded => "recorded",
        Estimates::Calibrated => "calibrated",
    };
    let policy = match printed.policy {
        Policy::Estimates => "admission by estimates",
        Policy::Feedback => "feedback",
    };
    text + &format!(
        "\nReplay of {policy} with {estimates} estimates\n{}\nScorecard\n{}\nReplay against the recording\n{}",
        printed.replay.render(),
        printed.scorecard.render(),
        printed.fidelity.render()
    )
}

/// The options `args` give.
fn options(mut args: impl Iterator<Item = String>) -> Result<Options> {
    let mut store = None;
    let mut memory = None;
    let mut critical = None;
    let mut ram = None;
    let mut swap = None;
    let mut cores = None;
    let mut agent_cores = Cpu::DEFAULT_AGENT_CORES;
    let mut load = Load::default();
    let mut estimates = Estimates::Calibrated;
    let mut hours = 24;
    let mut json = false;
    let mut policies = vec![Policy::Estimates];
    let mut reaction = Reaction::default();
    let mut ramped = false;
    let mut follow = false;
    let mut fitting = false;
    while let Some(arg) = args.next() {
        let mut value = || args.next().with_context(|| format!("{arg} takes a value"));
        match arg.as_str() {
            "--store" => store = Some(PathBuf::from(value()?)),
            "--memory-gib" => memory = Some(value()?.parse::<u64>()? << 30),
            "--critical-gib" => critical = Some(value()?.parse::<u64>()? << 30),
            "--ram-gib" => ram = Some(value()?.parse::<u64>()? << 30),
            "--swap-gib" => swap = Some(value()?.parse::<u64>()? << 30),
            "--cores" => cores = Some(value()?.parse::<u32>()?),
            "--agent-cores" => agent_cores = value()?.parse::<f64>()?,
            "--load" => {
                let value = value()?;
                load = serde_json::from_value(serde_json::Value::String(value.clone()))
                    .with_context(|| format!("--load is light, balanced or full, not {value}"))?;
            }
            "--estimates" => {
                estimates = match value()?.as_str() {
                    "recorded" => Estimates::Recorded,
                    "calibrated" => Estimates::Calibrated,
                    other => bail!("--estimates is recorded or calibrated, not {other}"),
                }
            }
            "--hours" => hours = value()?.parse()?,
            "--policy" => {
                policies = match value()?.as_str() {
                    "estimates" => vec![Policy::Estimates],
                    "feedback" => vec![Policy::Feedback],
                    "both" => vec![Policy::Estimates, Policy::Feedback],
                    other => bail!("--policy is estimates, feedback or both, not {other}"),
                }
            }
            "--delay-seconds" => reaction.delay = Duration::from_secs(value()?.parse()?),
            "--paging-mib" => reaction.paging = Some(value()?.parse::<u64>()? << 20),
            "--pause-frees" => {
                reaction.pause_frees = value()?.parse::<f64>()?;
                if !(0.0..=1.0).contains(&reaction.pause_frees) {
                    bail!("--pause-frees is a share between 0 and 1");
                }
            }
            "--tokens" => reaction.tokens = true,
            "--ramped" => ramped = true,
            "--follow" => follow = true,
            "--fitting" => fitting = true,
            "--json" => json = true,
            other => bail!("unknown option {other}"),
        }
    }
    let work = memory.context("--memory-gib gives the memory the machine's work may use")?;
    let cores = cores.context("--cores gives the machine's cores")?;
    let swap = match (ram, swap) {
        (Some(ram), disk) => Some(Swap {
            ram,
            disk: disk.unwrap_or(0),
            // The store records no working sets.
            used_percent: 100,
            judges_overlap: true,
        }),
        (None, Some(_)) => bail!("--swap-gib needs --ram-gib, the RAM that swap follows"),
        (None, None) => None,
    };
    let cpu = Cpu::new(cores, agent_cores)
        .context("--cores is at least 1, and --agent-cores between 0 and --cores")?;
    Ok(Options {
        store: store.context("--store names the copy of the store")?,
        memory: Memory {
            work,
            critical: critical.unwrap_or(work),
            swap,
        },
        cpu,
        load,
        estimates,
        window: Duration::from_secs(hours * 3600),
        policies,
        reaction,
        ramped,
        follow,
        fitting,
        json,
    })
}
