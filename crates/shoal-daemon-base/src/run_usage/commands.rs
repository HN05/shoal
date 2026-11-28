//! The estimate of a `shoal run` command, which reads its family's runs
//! while its arguments have none, and the repository's commands while its
//! family has no whole runs either. docs/design/queue.md says why these
//! take a median.
use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::runs::{CommandEstimate, CommandKey, EstimateSource};

use super::{PERCENTILE, RunKey, WHOLE, WHOLE_RUNS, counted_peak, expected_memory, percentile};

/// The share of the family's runs, or of the repository's command
/// estimates, a fallback covers: their median.
const MEDIAN: f64 = 0.5;

/// What a run of `command` in `repository` is expected to use: its own
/// estimate, else the median peak of its family's latest [`WHOLE_RUNS`]
/// whole runs, else the median of the repository's command estimates, none
/// before the repository has run a command.
pub fn expected_command_memory(
    db: &Connection,
    repository: &RepositoryId,
    command: &CommandKey,
) -> Result<Option<CommandEstimate>> {
    let key = RunKey::Command(command.clone());
    let estimate = match expected_memory(db, repository, &key)? {
        Some(own) => Some((own, EstimateSource::Own)),
        None => fallback(db, repository, &key)?,
    };
    Ok(estimate.map(|(memory, source)| CommandEstimate { memory, source }))
}

/// What a run of `key`, which has no runs of its own, is expected to use,
/// with whose runs say so.
fn fallback(
    db: &Connection,
    repository: &RepositoryId,
    key: &RunKey,
) -> Result<Option<(u64, EstimateSource)>> {
    if let Some(family) = family_median(db, repository, key)? {
        return Ok(Some((family, EstimateSource::Family)));
    }
    let median = repository_median(db, repository)?;
    Ok(median.map(|median| (median, EstimateSource::Repository)))
}

/// The median peak of the latest [`WHOLE_RUNS`] whole runs of the family
/// of `key`, none for a key without a family or a family without whole
/// runs.
fn family_median(db: &Connection, repository: &RepositoryId, key: &RunKey) -> Result<Option<u64>> {
    let Some(family) = key.family() else {
        return Ok(None);
    };
    let mut statement = db.prepare(&format!(
        "SELECT peak_memory, oom_killed FROM run_usage
         WHERE repository_id=?1 AND family=?2 AND {WHOLE}
         ORDER BY ended_at DESC, rowid DESC LIMIT ?3"
    ))?;
    let rows = statement.query_map(params![repository, family, WHOLE_RUNS], |row| {
        Ok(counted_peak(row.get(0)?, row.get(1)?))
    })?;
    let peaks: Vec<f64> = rows.collect::<rusqlite::Result<_>>()?;
    Ok((!peaks.is_empty()).then(|| percentile(peaks, MEDIAN) as u64))
}

/// The median of the estimates of the commands `repository` has run.
fn repository_median(db: &Connection, repository: &RepositoryId) -> Result<Option<u64>> {
    let estimates: Vec<f64> = (command_runs(db, repository)?.into_iter())
        .map(|runs| runs.estimate())
        .collect();
    Ok((!estimates.is_empty()).then(|| percentile(estimates, MEDIAN) as u64))
}

/// The runs of one command key that its estimate reads.
#[derive(Default)]
struct KeyRuns {
    /// The counted peaks of its latest [`WHOLE_RUNS`] whole runs.
    whole: Vec<f64>,
    /// The highest peak of any of its runs.
    highest: i64,
}

impl KeyRuns {
    /// What [`expected_memory`] estimates of these runs.
    fn estimate(self) -> f64 {
        if self.whole.is_empty() {
            return self.highest as f64;
        }
        percentile(self.whole, PERCENTILE)
    }
}

/// The runs of each command key of `repository`.
fn command_runs(db: &Connection, repository: &RepositoryId) -> Result<Vec<KeyRuns>> {
    let mut statement = db.prepare(&format!(
        "SELECT key, peak_memory, oom_killed, {WHOLE} FROM run_usage
         WHERE repository_id=?1 AND kind='command'
         ORDER BY key, ended_at DESC, rowid DESC"
    ))?;
    let rows = statement.query_map([repository], |row| {
        let key: String = row.get(0)?;
        Ok((key, row.get::<_, i64>(1)?, row.get(2)?, row.get(3)?))
    })?;
    let mut keys: Vec<(String, KeyRuns)> = Vec::new();
    for row in rows {
        let (key, peak, oom_killed, whole) = row?;
        if keys.last().is_none_or(|(last, _)| *last != key) {
            keys.push((key, KeyRuns::default()));
        }
        let (_, runs) = keys.last_mut().expect("a key was pushed");
        runs.highest = runs.highest.max(peak);
        if whole && runs.whole.len() < WHOLE_RUNS as usize {
            runs.whole.push(counted_peak(peak, oom_killed));
        }
    }
    Ok(keys.into_iter().map(|(_, runs)| runs).collect())
}

#[cfg(test)]
mod tests;
