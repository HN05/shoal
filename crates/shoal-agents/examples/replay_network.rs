//! Replay the work copies of several machines' stores recorded, with the
//! hub placing their pooled starts and CI jobs under each placement policy,
//! and print the pooled work's waits and runs side by side.
//! `scripts/replay_network.py` copies the stores and runs it.
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use shoal_agents::queue::replay::{
    self, Cpu, Estimates, Memory,
    network::{self, Comparison, recording::MachineRecorded},
    recording::{self, LeftOut, WithoutWaits},
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::time::UnixTime;

const RECORDED: shoal_store::Schemas = &[&shoal_daemon_base::SCHEMA, &shoal_agents::SCHEMA];

struct Options {
    machines: Vec<MachineOption>,
    estimates: Estimates,
    /// How far before the latest recorded start of any machine the replay
    /// begins.
    window: Duration,
    json: bool,
}

struct MachineOption {
    name: String,
    memory: Memory,
    cpu: Cpu,
    store: PathBuf,
    always_on: bool,
}

#[derive(Serialize)]
struct Printed {
    without_waits: BTreeMap<String, WithoutWaits>,
    left_out: BTreeMap<String, LeftOut>,
    estimates: Estimates,
    replay: Comparison,
}

fn main() -> Result<()> {
    let options = options(std::env::args().skip(1))?;
    let connections = (options.machines.iter())
        .map(|machine| {
            let flags = OpenFlags::SQLITE_OPEN_READ_ONLY;
            Connection::open_with_flags(&machine.store, flags)
                .with_context(|| format!("open {}", machine.store.display()))
        })
        .collect::<Result<Vec<_>>>()?;
    let dbs = (connections.iter())
        .map(|db| shoal_store::test_support::read_with(db, RECORDED))
        .collect::<Result<Vec<_>>>()?;
    let latest = dbs
        .iter()
        .map(|db| recording::latest_start(db))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .max();
    let since = latest.map_or(UnixTime::EPOCH, |latest| latest - options.window);
    let mut machines = Vec::new();
    let mut without_waits = BTreeMap::new();
    for (machine, db) in options.machines.iter().zip(&dbs) {
        let recorded = recording::read_since(db, since)?;
        without_waits.insert(machine.name.clone(), recorded.without_waits());
        machines.push(MachineRecorded {
            name: machine.name.clone(),
            always_on: machine.always_on,
            memory: machine.memory,
            cpu: machine.cpu,
            recorded,
            origins: origins(db.state()),
        });
    }
    let (machines, left_out) = network::recording::network(machines);
    let printed = Printed {
        without_waits,
        left_out,
        estimates: options.estimates,
        replay: network::compare(&machines, replay::HORIZON, options.estimates),
    };
    match options.json {
        true => shoal_core::outln!("{}", serde_json::to_string_pretty(&printed)?),
        false => shoal_core::out!("{}", text(&printed)),
    }
    Ok(())
}

/// What names each repository of `state` across machines: its name, since
/// a copy of a store carries no checkout to read its remote from.
fn origins(state: &shoal_store::State) -> HashMap<RepositoryId, String> {
    (shoal_store::repositories::repositories(state).into_iter())
        .map(|repository| (repository.id.clone(), repository.display_name().to_owned()))
        .collect()
}

fn text(printed: &Printed) -> String {
    let mut text = String::new();
    for (name, without_waits) in &printed.without_waits {
        let lines = without_waits.render();
        if !lines.is_empty() {
            text += &format!("{name}: {lines}");
        }
    }
    for (name, left_out) in &printed.left_out {
        if left_out.lost + left_out.stopped > 0 {
            text += &format!(
                "{name}: left out {} waits whose runs were lost and {} that Shoal stopped\n",
                left_out.lost, left_out.stopped
            );
        }
    }
    let estimates = match printed.estimates {
        Estimates::Recorded => "recorded",
        Estimates::Calibrated => "calibrated",
    };
    text + &format!(
        "Replay with {estimates} estimates\n{}",
        printed.replay.render()
    )
}

fn options(mut args: impl Iterator<Item = String>) -> Result<Options> {
    let mut machines = Vec::new();
    let mut intermittent = Vec::new();
    let mut agent_cores = Cpu::DEFAULT_AGENT_CORES;
    let mut estimates = Estimates::Calibrated;
    let mut hours = 24;
    let mut json = false;
    while let Some(arg) = args.next() {
        let mut value = || args.next().with_context(|| format!("{arg} takes a value"));
        match arg.as_str() {
            "--machine" => machines.push(value()?),
            "--intermittent" => intermittent.push(value()?),
            "--agent-cores" => agent_cores = value()?.parse::<f64>()?,
            "--estimates" => {
                estimates = match value()?.as_str() {
                    "recorded" => Estimates::Recorded,
                    "calibrated" => Estimates::Calibrated,
                    other => bail!("--estimates is recorded or calibrated, not {other}"),
                }
            }
            "--hours" => hours = value()?.parse()?,
            "--json" => json = true,
            other => bail!("unknown option {other}"),
        }
    }
    if machines.is_empty() {
        bail!("--machine NAME:GIB:CORES:STORE names each machine to replay");
    }
    let mut machines = (machines.iter())
        .map(|value| machine(value, agent_cores))
        .collect::<Result<Vec<_>>>()?;
    for name in &intermittent {
        let machine = (machines.iter_mut()).find(|machine| machine.name == *name);
        machine
            .with_context(|| format!("--intermittent {name} names no --machine"))?
            .always_on = false;
    }
    Ok(Options {
        machines,
        estimates,
        window: Duration::from_secs(hours * 3600),
        json,
    })
}

/// The machine `NAME:GIB:CORES:STORE` names: its name, the memory its work
/// may use, which is critical past that, its cores, each running agent
/// loading `agent_cores` of them, and its copy of the store.
fn machine(value: &str, agent_cores: f64) -> Result<MachineOption> {
    let mut parts = value.splitn(4, ':');
    let (Some(name), Some(gib), Some(cores), Some(store)) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        bail!("--machine takes NAME:GIB:CORES:STORE, not {value}");
    };
    let work = gib.parse::<u64>()? << 30;
    Ok(MachineOption {
        name: name.to_owned(),
        memory: Memory {
            work,
            critical: work,
            swap: None,
        },
        cpu: Cpu::new(cores.parse()?, agent_cores).with_context(|| {
            format!("{name} needs a core, and --agent-cores between 0 and its {cores} cores")
        })?,
        store: PathBuf::from(store),
        always_on: true,
    })
}
