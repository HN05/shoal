use crate::edits::EditAuthor;

use super::{Content, Summary};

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
            Self::Session { sessions } => count(sessions.sessions.len(), 0),
            // Left-running processes or a recorded turn are usage too, once
            // every execution has exited.
            Self::Usage(usage) => {
                let used = !usage.executions.is_empty()
                    || usage.leftover_count > 0
                    || usage.tokens.is_some();
                used.then_some(Summary::Count {
                    count: usage.executions.len(),
                    noted: usage.leftover_count,
                })
            }
            Self::Permission { error, .. } => error.clone().map(|error| Summary::Unread { error }),
            Self::Cleanup(cleanup) => Some(Summary::Text {
                text: cleanup.reason.to_string(),
            }),
        }
    }
}

/// `count` items, `noted` of them needing attention; none when empty.
fn count(count: usize, noted: usize) -> Option<Summary> {
    (count > 0).then_some(Summary::Count { count, noted })
}
