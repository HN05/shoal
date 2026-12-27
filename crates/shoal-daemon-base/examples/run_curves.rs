//! Print the runs a copy of a machine's store keeps of one key, with their
//! curves, as JSON for tests that replay them.
//! `scripts/run_curves.py` copies the store and runs it.
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use shoal_curves::Curve;
use shoal_daemon_base::run_usage::{RunKey, RunUsage, runs_since};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::runs::CommandKey;
use shoal_protocol::time::UnixTime;
use shoal_store::State;

/// The schemas whose records the runs are read from.
const RECORDED: shoal_store::Schemas = &[&shoal_daemon_base::SCHEMA];

/// What the command line asks for.
struct Options {
    store: PathBuf,
    /// The repository's ID, path or name.
    repository: String,
    key: RunKey,
}

/// The runs of one key, the earliest ended first.
#[derive(Serialize)]
struct Fixture {
    repository: RepositoryId,
    key: RunKey,
    runs: Vec<Run>,
}

/// One run as the fixture holds it.
#[derive(Serialize)]
struct Run {
    ended_at: UnixTime,
    whole: bool,
    oom_killed: bool,
    peak_memory: u64,
    /// In seconds.
    duration: u64,
    curve: Curve,
}

impl Run {
    fn of(usage: RunUsage) -> Self {
        Self {
            ended_at: usage.ended_at,
            whole: usage.whole,
            oom_killed: usage.oom_killed,
            peak_memory: usage.peak_memory,
            duration: usage.duration.as_secs(),
            curve: usage.curve,
        }
    }
}

fn main() -> Result<()> {
    let options = options(std::env::args().skip(1))?;
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY;
    let db = Connection::open_with_flags(&options.store, flags)
        .with_context(|| format!("open {}", options.store.display()))?;
    let db = shoal_store::test_support::read_with(&db, RECORDED)?;
    let state = db.state();
    let repository = repository(state, &options.repository)?;
    let runs = (runs_since(state, UnixTime::EPOCH)?.into_iter())
        .filter(|run| run.repository == repository && run.key == options.key)
        .map(|run| Run::of(run.usage))
        .collect();
    let fixture = Fixture {
        repository,
        key: options.key,
        runs,
    };
    shoal_core::outln!("{}", serde_json::to_string_pretty(&fixture)?);
    Ok(())
}

/// The ID of the one repository whose ID, path or name is `named`.
fn repository(state: &State, named: &str) -> Result<RepositoryId> {
    let matching: Vec<RepositoryId> = (shoal_store::repositories::repositories(state).into_iter())
        .filter(|repository| {
            repository.id.as_str() == named
                || repository.path.to_str() == Some(named)
                || repository.name.as_deref() == Some(named)
        })
        .map(|repository| repository.id)
        .collect();
    match <[RepositoryId; 1]>::try_from(matching) {
        Ok([id]) => Ok(id),
        Err(matching) if matching.is_empty() => bail!("no repository is {named}"),
        Err(_) => bail!("more than one repository is {named}"),
    }
}

/// The options `args` give: `--store`, `--repository` and one key, as
/// `--command NAME`, `--ci-job WORKFLOW NAME LABELS`, its labels separated by
/// commas, `--seed-build CACHE` or, last, `--argv WORD…`.
fn options(mut args: impl Iterator<Item = String>) -> Result<Options> {
    let (mut store, mut repository, mut key) = (None, None, None);
    while let Some(arg) = args.next() {
        let mut value = || args.next().with_context(|| format!("{arg} takes a value"));
        match arg.as_str() {
            "--store" => store = Some(PathBuf::from(value()?)),
            "--repository" => repository = Some(value()?),
            "--command" => key = Some(RunKey::Command(CommandKey::Named(value()?))),
            "--ci-job" => {
                let (workflow, name, labels) = (value()?, value()?, value()?);
                key = Some(RunKey::CiJob {
                    workflow,
                    name,
                    labels: labels.split(',').map(str::to_owned).collect(),
                });
            }
            "--seed-build" => key = Some(RunKey::SeedBuild { cache: value()? }),
            "--argv" => key = Some(RunKey::Command(CommandKey::Argv(args.by_ref().collect()))),
            other => bail!("unknown option {other}"),
        }
    }
    Ok(Options {
        store: store.context("--store names the copy of the store")?,
        repository: repository.context("--repository names the repository")?,
        key: key.context("--command, --argv, --ci-job or --seed-build names the key")?,
    })
}
