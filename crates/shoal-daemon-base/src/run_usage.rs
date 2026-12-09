//! What the runs Shoal measures used, kept by repository, kind and key, and
//! the memory a run of a key is expected to use, which admission counts it
//! at. docs/design/queue.md says why the estimate reads what it does.
use shoal_store::Write;
use std::{collections::HashMap, time::Duration};

use crate::jobs::JobStop;
use anyhow::Result;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::QueuedJob;
use shoal_protocol::placement::snapshot::DEMAND_WINDOW;
use shoal_protocol::runs::CommandKey;
use shoal_store::records::Json;

use crate::time::UnixTime;

mod commands;
pub use commands::expected_command_memory;

/// How many of a key's latest whole runs its estimate reads, whatever
/// their age.
const WHOLE_RUNS: i64 = 30;

/// The share of a key's whole runs whose peaks its estimate covers.
const PERCENTILE: f64 = 0.95;

/// How much more than its peak a run the kernel's OOM killer hit counts
/// at, since it needed more than it got.
const OOM_KILLED_FACTOR: f64 = 1.2;

/// How far back the runs a key's median duration reads ended, which the
/// hub compares machines' speeds by.
pub const MEDIAN_WINDOW: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How long a key's runs are kept after its latest one ended.
const KEPT_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);

shoal_store::stored_record! {
    /// A run's key as the runs table keeps it, within the kind its row
    /// names.
    KeyRecord(StoredKey) in run_usage.key;
    schema = crate::SCHEMA;
    samples = tests::keys();
}

shoal_store::stored_record! {
    /// What a run used, beside its key and how it ended.
    RunRecord(StoredRun) in run_usage.record;
    schema = crate::SCHEMA;
    samples = tests::runs();
}

/// What a run used: the most memory it held, and how long it ran, which a
/// run recorded before Shoal measured that lacks; with what admission
/// counted it at, the seconds of each of its pauses and what Shoal stopped
/// it for, which a run recorded before Shoal kept them lacks.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct StoredRun {
    peak_memory: u64,
    duration: Option<u64>,
    estimate: Option<u64>,
    pauses: Vec<u64>,
    stop: Option<RunStop>,
}

shoal_store::stored_record! {
    /// The family of a `shoal run` command's key, the words its runs share.
    FamilyRecord(Vec<String>) in run_usage.family;
    schema = crate::SCHEMA;
    samples = tests::families();
}

/// What tells runs apart whose peaks one estimate reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunKey {
    /// A CI job, by its workflow and job name.
    CiJob { workflow: String, name: String },
    /// A `shoal run` command.
    Command(CommandKey),
    /// The repository's seed build.
    SeedBuild,
}

impl RunKey {
    /// The key of the runs of `job`: its workflow and job name.
    pub fn ci_job(job: &QueuedJob) -> Self {
        Self::CiJob {
            workflow: job.run.workflow.clone().unwrap_or_default(),
            name: job.job.name.clone(),
        }
    }

    /// The key the runs table keeps as `stored` within `kind`.
    fn of(stored: StoredKey, kind: &str) -> Result<Self> {
        Ok(match (kind, stored) {
            ("ci_job", StoredKey::CiJob(workflow, name)) => Self::CiJob { workflow, name },
            ("command", StoredKey::Command(key)) => Self::Command(key),
            ("seed_build", StoredKey::SeedBuild(Seed::Seed)) => Self::SeedBuild,
            (kind, _) => anyhow::bail!("a run of kind {kind} keeps a key of another kind"),
        })
    }

    /// The kind the runs table records it as.
    fn kind(&self) -> &'static str {
        match self {
            Self::CiJob { .. } => "ci_job",
            Self::Command(_) => "command",
            Self::SeedBuild => "seed_build",
        }
    }

    /// The key the runs table records it as, within its kind.
    fn stored(&self) -> Json<KeyRecord> {
        Json::new(match self {
            Self::CiJob { workflow, name } => StoredKey::CiJob(workflow.clone(), name.clone()),
            Self::Command(key) => StoredKey::Command(key.clone()),
            Self::SeedBuild => StoredKey::SeedBuild(Seed::Seed),
        })
    }

    /// The family the runs table records a command as, none for other keys
    /// and configured commands.
    fn family(&self) -> Option<Json<FamilyRecord>> {
        let Self::Command(key) = self else {
            return None;
        };
        Some(Json::new(key.family()?.to_vec()))
    }
}

/// A [`RunKey`] as the runs table keeps it, without the kind its row names.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
enum StoredKey {
    /// A CI job's workflow and name.
    CiJob(String, String),
    Command(CommandKey),
    SeedBuild(Seed),
}

/// The one key of the seed build.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Seed {
    Seed,
}

/// What a run used.
#[derive(Debug, Clone, PartialEq)]
pub struct RunUsage {
    pub ended_at: UnixTime,
    /// The most memory it held, what it had swapped out included.
    pub peak_memory: u64,
    pub duration: Duration,
    /// Whether it ran to its end, rather than being cut short, as when load
    /// protection or the user stopped it.
    pub whole: bool,
    /// Whether the kernel's OOM killer killed a process of it.
    pub oom_killed: bool,
    /// The bytes admission counted it at as it started, none where it
    /// counted none.
    pub estimate: Option<u64>,
    /// How long each pause higher-ranked work made it take lasted.
    pub pauses: Vec<Duration>,
    /// What Shoal stopped it for, where Shoal cut it short.
    pub stop: Option<RunStop>,
}

/// What Shoal stopped a run for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunStop {
    /// Load or disk protection.
    Protection,
    /// Higher-ranked work took its memory where a pause could not free it.
    Displaced,
    /// A pause for higher-ranked work outlasted its limit.
    LongPause,
    /// Anything else, such as `shoal stop` or the machine's sleep.
    Other,
}

impl RunStop {
    /// What Shoal stopped a CI job's run for, as `stop` names it.
    pub fn of_job(stop: JobStop) -> Self {
        match stop {
            JobStop::Overload(_) => Self::Protection,
            JobStop::Stop
            | JobStop::DaemonStop
            | JobStop::SystemShutdown
            | JobStop::Sleep
            | JobStop::Pause
            | JobStop::Removal
            | JobStop::Overrun
            | JobStop::Untaken
            | JobStop::Signal(_) => Self::Other,
        }
    }
}

impl RunUsage {
    /// The record the runs table keeps of it.
    fn stored(&self) -> StoredRun {
        StoredRun {
            peak_memory: self.peak_memory,
            duration: Some(self.duration.as_secs()),
            estimate: self.estimate,
            pauses: self.pauses.iter().map(Duration::as_secs).collect(),
            stop: self.stop,
        }
    }

    /// The run a row ended at `ended_at` with `whole` and `oom_killed`
    /// keeps as `stored`, which counts a duration it did not record as
    /// none.
    fn of(stored: StoredRun, ended_at: UnixTime, whole: bool, oom_killed: bool) -> Self {
        Self {
            ended_at,
            peak_memory: stored.peak_memory,
            duration: Duration::from_secs(stored.duration.unwrap_or(0)),
            whole,
            oom_killed,
            estimate: stored.estimate,
            pauses: stored.pauses.into_iter().map(Duration::from_secs).collect(),
            stop: stored.stop,
        }
    }
}

/// A run the runs table keeps, with its repository and key.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedRun {
    pub repository: RepositoryId,
    pub key: RunKey,
    pub usage: RunUsage,
}

/// Keep `run` as the latest run of `key` in `repository`, forgetting the
/// runs no estimate reads any more.
pub fn record_run(
    db: &Write<'_>,
    repository: &RepositoryId,
    key: &RunKey,
    run: &RunUsage,
) -> Result<()> {
    let record = Json::<RunRecord>::new(run.stored());
    db.execute(
        "INSERT INTO run_usage(repository_id,kind,key,family,ended_at,whole,oom_killed,record)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            repository,
            key.kind(),
            key.stored(),
            key.family(),
            run.ended_at,
            run.whole,
            run.oom_killed,
            record,
        ],
    )?;
    let ended = run.ended_at;
    forget_unread_runs(
        db,
        repository,
        key,
        ended - MEDIAN_WINDOW,
        ended - DEMAND_WINDOW,
    )?;
    forget_idle_keys(db, run.ended_at - KEPT_FOR)
}

/// The runs of every key that ended since `since`, the earliest first.
pub fn runs_since(db: &Connection, since: UnixTime) -> Result<Vec<RecordedRun>> {
    let mut statement = db.prepare(
        "SELECT repository_id, key, kind, ended_at, whole, oom_killed, record FROM run_usage
         WHERE ended_at>=?1 ORDER BY ended_at, rowid",
    )?;
    let rows = statement.query_map([since], |row| {
        let stored = row.get::<_, Json<KeyRecord>>(1)?.into_inner();
        let kind: String = row.get(2)?;
        let run = row.get::<_, Json<RunRecord>>(6)?.into_inner();
        Ok((
            row.get::<_, RepositoryId>(0)?,
            stored,
            kind,
            RunUsage::of(run, row.get(3)?, row.get(4)?, row.get(5)?),
        ))
    })?;
    let mut runs = Vec::new();
    for row in rows {
        let (repository, stored, kind, usage) = row?;
        runs.push(RecordedRun {
            repository,
            key: RunKey::of(stored, &kind)?,
            usage,
        });
    }
    Ok(runs)
}

/// How long the CI jobs and commands of each repository ran, of those that
/// ended since `since`, which placement reads as the repository's demand.
pub fn busy_since(db: &Connection, since: UnixTime) -> Result<HashMap<RepositoryId, Duration>> {
    let mut statement = db.prepare(
        "SELECT repository_id, record FROM run_usage
         WHERE ended_at>=?1 AND kind IN ('ci_job','command')",
    )?;
    let rows = statement.query_map([since], |row| {
        let run = row.get::<_, Json<RunRecord>>(1)?.into_inner();
        Ok((row.get::<_, RepositoryId>(0)?, run.duration))
    })?;
    let mut busy: HashMap<RepositoryId, Duration> = HashMap::new();
    for row in rows {
        if let (repository, Some(seconds)) = row? {
            *busy.entry(repository).or_default() += Duration::from_secs(seconds);
        }
    }
    Ok(busy)
}

/// What a run of `key` in `repository` is expected to use: the
/// [`PERCENTILE`] of the peaks of its latest [`WHOLE_RUNS`] whole runs, or
/// while it has none the highest peak of a run cut short, none before it
/// has run.
pub fn expected_memory(
    db: &Connection,
    repository: &RepositoryId,
    key: &RunKey,
) -> Result<Option<u64>> {
    let peaks = whole_peaks(db, repository, key)?;
    if peaks.is_empty() {
        return highest_peak(db, repository, key);
    }
    Ok(Some(percentile(peaks, PERCENTILE) as u64))
}

/// The median duration of a key's runs, which the hub compares machines'
/// speeds by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MedianDuration {
    pub repository: RepositoryId,
    /// The key's kind and text as the runs table records them, which tell
    /// it from other keys on every machine.
    pub run: String,
    pub seconds: u64,
}

/// The median duration of each key's whole runs that ended in the
/// [`MEDIAN_WINDOW`] before `now`, leaving out those the OOM killer hit,
/// which ran short of memory rather than at the machine's speed.
pub fn median_durations(db: &Connection, now: UnixTime) -> Result<Vec<MedianDuration>> {
    let since = now - MEDIAN_WINDOW;
    let medians = (durations_by_key(db, since)?.into_iter())
        .map(|((repository, run), durations)| MedianDuration {
            repository,
            run,
            seconds: median(&durations),
        })
        .collect();
    Ok(medians)
}

/// Which repository a key's runs are of, and the key as a
/// [`MedianDuration`] names it.
type Keyed = (RepositoryId, String);

/// The durations of the runs [`median_durations`] reads, by key, each
/// key's in order.
fn durations_by_key(db: &Connection, since: UnixTime) -> Result<Vec<(Keyed, Vec<u64>)>> {
    let mut statement = db.prepare(&format!(
        "SELECT repository_id, kind, key, record FROM run_usage
         WHERE {TIMED} AND ended_at>=?1
         ORDER BY repository_id, kind, key"
    ))?;
    let rows = statement.query_map([since], |row| {
        let (kind, key): (String, String) = (row.get(1)?, row.get(2)?);
        let run = row.get::<_, Json<RunRecord>>(3)?.into_inner();
        Ok(((row.get(0)?, format!("{kind} {key}")), run.duration))
    })?;
    let mut keys: Vec<(Keyed, Vec<u64>)> = Vec::new();
    for row in rows {
        let (key, Some(seconds)) = row? else {
            continue;
        };
        match keys.last_mut() {
            Some((last, durations)) if *last == key => durations.push(seconds),
            _ => keys.push((key, vec![seconds])),
        }
    }
    for (_, durations) in &mut keys {
        durations.sort_unstable();
    }
    Ok(keys)
}

/// The median of `sorted`, which holds at least one duration.
fn median(sorted: &[u64]) -> u64 {
    let middle = sorted.len() / 2;
    match sorted.len() % 2 {
        1 => sorted[middle],
        _ => (sorted[middle - 1] + sorted[middle]) / 2,
    }
}

/// The condition that selects the runs of the key of repository `?1`,
/// kind `?2` and text `?3`.
const KEY: &str = "repository_id=?1 AND kind=?2 AND key=?3";

/// The condition that selects the runs an estimate reads as whole: one the
/// OOM killer hit needed at least what it held, however it ended.
const WHOLE: &str = "(whole OR oom_killed)";

/// The condition that selects the runs a median reads, of those in its
/// window, once those without a recorded duration are left out.
const TIMED: &str = "(whole AND NOT oom_killed)";

/// The peaks of the latest [`WHOLE_RUNS`] whole runs of `key`, each one the
/// OOM killer hit raised by [`OOM_KILLED_FACTOR`].
fn whole_peaks(db: &Connection, repository: &RepositoryId, key: &RunKey) -> Result<Vec<f64>> {
    let mut statement = db.prepare(&format!(
        "SELECT record, oom_killed FROM run_usage WHERE {KEY} AND {WHOLE}
         ORDER BY ended_at DESC, rowid DESC LIMIT ?4"
    ))?;
    let rows = statement.query_map(
        params![repository, key.kind(), key.stored(), WHOLE_RUNS],
        |row| Ok(counted_peak(peak(row, 0)?, row.get(1)?)),
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The peak of the run whose record is the column `index` of `row`.
fn peak(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<u64> {
    Ok(row
        .get::<_, Json<RunRecord>>(index)?
        .into_inner()
        .peak_memory)
}

/// The peak an estimate counts of a whole run that reached `peak`, raised
/// by [`OOM_KILLED_FACTOR`] when the OOM killer hit it.
fn counted_peak(peak: u64, oom_killed: bool) -> f64 {
    peak as f64 * if oom_killed { OOM_KILLED_FACTOR } else { 1.0 }
}

/// The highest peak among the runs of `key`.
fn highest_peak(db: &Connection, repository: &RepositoryId, key: &RunKey) -> Result<Option<u64>> {
    let mut statement = db.prepare(&format!("SELECT record FROM run_usage WHERE {KEY}"))?;
    let peaks = statement.query_map(params![repository, key.kind(), key.stored()], |row| {
        peak(row, 0)
    })?;
    Ok(peaks
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .max())
}

/// The peak that the `share` of `peaks`, at least one, reach no higher
/// than, interpolated between the two nearest.
fn percentile(mut peaks: Vec<f64>, share: f64) -> f64 {
    peaks.sort_by(f64::total_cmp);
    let rank = share * (peaks.len() - 1) as f64;
    let below = rank.floor() as usize;
    let above = (below + 1).min(peaks.len() - 1);
    peaks[below] + (peaks[above] - peaks[below]) * (rank - below as f64)
}

/// Forget the whole runs of `key` before its latest [`WHOLE_RUNS`], unless
/// a median from `median_since` reads them, and its runs cut short once it
/// has a whole one, among those that ended before `demand_since`, from
/// which placement reads every run as its repository's demand.
fn forget_unread_runs(
    db: &Write<'_>,
    repository: &RepositoryId,
    key: &RunKey,
    median_since: UnixTime,
    demand_since: UnixTime,
) -> Result<()> {
    let runs = key_runs(db, repository, key)?;
    let mut delete = db.prepare_cached("DELETE FROM run_usage WHERE rowid=?1")?;
    for row in unread(&runs, median_since, demand_since) {
        delete.execute([row])?;
    }
    Ok(())
}

/// A kept run of one key, as [`unread`] decides over it.
#[derive(Debug, Clone, Copy)]
struct KeptRun {
    row: i64,
    ended_at: UnixTime,
    whole: bool,
    oom_killed: bool,
    timed: bool,
}

impl KeptRun {
    /// Whether an estimate reads it as whole, as [`WHOLE`] selects it.
    fn counts_whole(&self) -> bool {
        self.whole || self.oom_killed
    }

    /// Whether a median from `since` reads it.
    fn read_by_median(&self, since: UnixTime) -> bool {
        self.whole && !self.oom_killed && self.timed && self.ended_at >= since
    }
}

/// The runs of `key` in `repository`, the latest first.
fn key_runs(db: &Connection, repository: &RepositoryId, key: &RunKey) -> Result<Vec<KeptRun>> {
    let mut statement = db.prepare(&format!(
        "SELECT rowid, ended_at, whole, oom_killed, record FROM run_usage WHERE {KEY}
         ORDER BY ended_at DESC, rowid DESC"
    ))?;
    let runs = statement.query_map(params![repository, key.kind(), key.stored()], |row| {
        let run = row.get::<_, Json<RunRecord>>(4)?.into_inner();
        Ok(KeptRun {
            row: row.get(0)?,
            ended_at: row.get(1)?,
            whole: row.get(2)?,
            oom_killed: row.get(3)?,
            timed: run.duration.is_some(),
        })
    })?;
    Ok(runs.collect::<rusqlite::Result<_>>()?)
}

/// The rows of `runs`, one key's latest first, that neither an estimate,
/// nor a median from `median_since`, nor placement's demand from
/// `demand_since` reads: whole runs before the latest [`WHOLE_RUNS`], and
/// runs cut short once the key has a whole one.
fn unread(runs: &[KeptRun], median_since: UnixTime, demand_since: UnixTime) -> Vec<i64> {
    let estimated: Vec<i64> = (runs.iter())
        .filter(|run| run.counts_whole())
        .take(WHOLE_RUNS as usize)
        .map(|run| run.row)
        .collect();
    let has_whole = !estimated.is_empty();
    (runs.iter())
        .filter(|run| run.ended_at < demand_since)
        .filter(|run| !estimated.contains(&run.row))
        .filter(|run| !run.read_by_median(median_since))
        .filter(|run| run.counts_whole() || has_whole)
        .map(|run| run.row)
        .collect()
}

/// Forget every key whose latest run ended before `before`.
fn forget_idle_keys(db: &Write<'_>, before: UnixTime) -> Result<()> {
    db.execute(
        "DELETE FROM run_usage WHERE (repository_id,kind,key) IN (
             SELECT repository_id,kind,key FROM run_usage
             GROUP BY repository_id,kind,key HAVING max(ended_at)<?1)",
        [before],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
