use crate::edits::EditAuthor;
use crate::forge::ci::JobState;

use super::{Content, Sessions, Summary};

impl Content {
    /// What an overview says of the section; none when it holds nothing.
    pub fn summary(&self) -> Option<Summary> {
        match self {
            Self::Progress { progress } => {
                let progress = progress.as_ref()?;
                let steps = (!progress.steps.is_empty())
                    .then(|| format!("{}/{} steps", progress.done(), progress.steps.len()));
                let text = progress.status.clone().or(steps)?;
                Some(Summary::Text { text })
            }
            Self::Blocker { blockers } => count(blockers.len(), 0),
            Self::Log { entries } => Some(Summary::Latest {
                entry: Box::new(entries.last()?.clone()),
            }),
            Self::Conflict { check } => {
                let check = check.as_ref()?;
                let mut paths: Vec<&String> = check
                    .files
                    .iter()
                    .chain(&check.changed_on_both_sides)
                    .collect();
                paths.sort();
                paths.dedup();
                count(paths.len(), check.files.len())
            }
            Self::Edit { edits } => {
                let mixed = (edits.iter()).filter(|edit| edit.author == EditAuthor::Mixed);
                count(edits.len(), mixed.count())
            }
            Self::Checkpoint { checkpoints } => count(checkpoints.len(), 0),
            Self::File { files } => count(files.len(), 0),
            Self::AlertFile { files } => count(files.len(), 0),
            Self::Lease(leases) => {
                let held = leases.holds.len()
                    + leases.ports.len()
                    + leases.resources.len()
                    + leases.simulators.len()
                    + usize::from(leases.containers.is_some());
                count(held, 0)
            }
            Self::Session(sessions) => sessions.summary(),
            // Left-running processes or a recorded turn are usage too, once
            // every execution has exited.
            Self::Usage(usage) => {
                let used = !usage.executions.is_empty()
                    || usage.leftover_count > 0
                    || usage.tokens.is_some()
                    || !usage.jobs.is_empty()
                    || !usage.waiting_jobs.is_empty();
                used.then_some(Summary::Count {
                    count: usage.executions.len(),
                    noted: usage.leftover_count,
                })
            }
            Self::Permission { error, .. } => error.clone().map(|error| Summary::Unread { error }),
            Self::Cleanup(cleanup) => Some(Summary::Text {
                text: cleanup.reason.to_string(),
            }),
            Self::Diff(page) => count(page.total, 0),
            Self::ThreadDiff { diffs } => count(diffs.len(), 0),
            Self::Code { references } => count(references.len(), 0),
            Self::Queue { entries } => count(entries.len(), 0),
            Self::MachineLease(leases) => count(leases.simulators.len(), 0),
            Self::Label { labels } => count(labels.len(), 0),
            Self::Branch { branches } => count(branches.len(), 0),
            Self::Commit(listed) => match listed.limit {
                Some(limit) => Some(Summary::Text {
                    text: format!("{limit} commits, the most the forge lists"),
                }),
                None => count(listed.commits.len(), 0),
            },
            Self::Job { jobs } => {
                let failed = jobs.iter().filter(|job| job.state == JobState::Failed);
                count(jobs.len(), failed.count())
            }
            Self::RunLog { logs } => count(logs.len(), 0),
            Self::Config {
                repository,
                worktree,
                ..
            } => count(
                1 + usize::from(repository.is_some()) + usize::from(worktree.is_some()),
                0,
            ),
            Self::MachineUsage(usage) => (usage.capacity.as_ref()).map(|capacity| Summary::Text {
                text: format!(
                    "{} heavy agents may start, {} waiting",
                    capacity.heavy_free, capacity.heavy_waiting
                ),
            }),
            Self::RunUsage { jobs } => {
                let running = (jobs.iter())
                    .filter(|job| job.started_at.is_some() && job.finished_at.is_none());
                let running = running.count();
                (!jobs.is_empty()).then(|| Summary::Text {
                    text: format!("{} jobs, {running} running", jobs.len()),
                })
            }
        }
    }
}

/// `count` items, `noted` of them needing attention; none when empty.
impl Sessions {
    /// How many sessions its agents reported; with none, whether its
    /// agent still has a state to show, such as a queued launch.
    fn summary(&self) -> Option<Summary> {
        let pending = self.turn.is_some()
            || self.sleep.is_some()
            || self.wake_at.is_some()
            || self.asleep.is_some()
            || self.restart.is_some()
            || self.queued.is_some()
            || self.turn_retry.is_some()
            || self.proxy_retry.is_some();
        count(self.sessions.sessions.len(), 0).or_else(|| {
            pending.then(|| Summary::Text {
                text: "no sessions yet".to_owned(),
            })
        })
    }
}

fn count(count: usize, noted: usize) -> Option<Summary> {
    (count > 0).then_some(Summary::Count { count, noted })
}
