use std::collections::BTreeMap;

use shoal_protocol::cleanup::{ManualCleanup, OutputCleanup, OutputOutcome, OutputSkip};

/// One choice for each space with outputs to reset, whose reset takes
/// every cache of it that has some.
pub(super) fn choices(cleanup: &ManualCleanup) -> impl Iterator<Item = (String, String)> {
    let mut savings: BTreeMap<_, (&OutputCleanup, u64)> = BTreeMap::new();
    for row in &cleanup.outputs {
        if let OutputOutcome::Reset { bytes } = row.outcome {
            savings.entry(&row.id).or_insert((row, 0)).1 += bytes;
        }
    }
    savings.into_values().map(|(row, bytes)| {
        (
            format!("{}{}", super::OUTPUTS, row.id),
            format!(
                "outputs    {} ({})  estimated savings of {bytes} bytes",
                row.space, row.id
            ),
        )
    })
}

pub(super) fn any(cleanup: &ManualCleanup) -> bool {
    choices(cleanup).next().is_some()
}
pub(super) fn failed(cleanup: &ManualCleanup) -> bool {
    cleanup
        .outputs
        .iter()
        .any(|row| matches!(row.outcome, OutputOutcome::Failed(_)))
}

pub(super) fn show(cleanup: &ManualCleanup) {
    for row in &cleanup.outputs {
        let line = line(&row.outcome, cleanup.dry_run);
        match &row.cache {
            Some(cache) => outln!("{}  {cache}  {line}", row.space),
            None => outln!("{}  {line}", row.space),
        }
    }
}

fn line(outcome: &OutputOutcome, dry_run: bool) -> String {
    match outcome {
        OutputOutcome::Reset { bytes } if dry_run => {
            format!("Would reset outputs (estimated savings of {bytes} bytes)")
        }
        OutputOutcome::Reset { bytes } => {
            format!("Reset outputs (estimated savings of {bytes} bytes)")
        }
        OutputOutcome::Failed(error) => format!("Output cleanup failed ({error})"),
        OutputOutcome::Skipped(reason) => format!("Skipped outputs: {}", skip(reason)),
    }
}

fn skip(reason: &OutputSkip) -> String {
    match reason {
        OutputSkip::Execution(name) => format!("execution running: {name}"),
        OutputSkip::NoSnapshot => "no warmed snapshot".into(),
        OutputSkip::Settings(parts) => format!("warm settings differ in {}", parts.join(", ")),
        OutputSkip::DependencyInput(path) => {
            format!("dependency input {path} differs from the snapshot")
        }
        OutputSkip::Tracked(path) => format!("{path} holds a tracked file"),
        OutputSkip::Filesystem(path) => format!("{path} is on another filesystem"),
        OutputSkip::NothingToGain => "nothing to gain".into(),
        OutputSkip::NoWorktree => "no worktree".into(),
        OutputSkip::NotReady => "worktree is not ready".into(),
    }
}

#[cfg(test)]
mod tests;
