use shoal_protocol::cleanup::{ManualCleanup, OutputOutcome, OutputSkip};

pub(super) fn choices(cleanup: &ManualCleanup) -> impl Iterator<Item = (String, String)> {
    cleanup.outputs.iter().filter_map(|row| {
        let OutputOutcome::Reset { bytes } = row.outcome else {
            return None;
        };
        Some((
            format!("{}{}", super::OUTPUTS, row.id),
            format!(
                "outputs    {} ({})  estimated savings of {bytes} bytes",
                row.space, row.id
            ),
        ))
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
        outln!("{}  {}", row.space, line(&row.outcome, cleanup.dry_run));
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
        OutputSkip::Process(name) => format!("process in worktree: {name}"),
        OutputSkip::NoSnapshot => "no seed snapshot".into(),
        OutputSkip::Settings(parts) => format!("seed settings differ in {}", parts.join(", ")),
        OutputSkip::DependencyInput(path) => {
            format!("dependency input {path} differs from the seed")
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
