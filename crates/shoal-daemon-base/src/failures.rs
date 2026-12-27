//! What failed in a cleanup pass, each failure in the space it concerns
//! where it concerns one.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use std::{collections::BTreeMap, fmt};

/// A step's failures in the spaces they concern. A step returns it as
/// its error so that the pass records each failure for its space rather
/// than for every space.
#[derive(Debug, Default)]
pub struct SpaceFailures(Vec<SpaceFailure>);

#[derive(Debug)]
struct SpaceFailure {
    id: SpaceId,
    name: SpaceName,
    error: String,
    alerts: bool,
}

impl SpaceFailures {
    /// Record that the step failed in the space `id`, named `name`.
    pub fn push(&mut self, id: &SpaceId, name: &SpaceName, error: &anyhow::Error) {
        self.record(id, name, error, true);
    }

    /// As [`Self::push`] for a failure a later pass clears on its own, such as
    /// a forge out of reach: the space shows it, and nobody is alerted.
    pub fn push_passing(&mut self, id: &SpaceId, name: &SpaceName, error: &anyhow::Error) {
        self.record(id, name, error, false);
    }

    fn record(&mut self, id: &SpaceId, name: &SpaceName, error: &anyhow::Error, alerts: bool) {
        self.0.push(SpaceFailure {
            id: id.to_owned(),
            name: name.clone(),
            error: format!("{error:#}"),
            alerts,
        });
    }

    pub fn into_result(self) -> Result<()> {
        match self.0.is_empty() {
            true => Ok(()),
            false => Err(self.into()),
        }
    }
}

impl fmt::Display for SpaceFailures {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let failures: Vec<_> = (self.0.iter())
            .map(|failure| format!("{}: {}", failure.name, failure.error))
            .collect();
        f.write_str(&failures.join("; "))
    }
}

impl std::error::Error for SpaceFailures {}

/// The failed steps of one pass: those that concern no space, and each
/// space's own.
#[derive(Debug, Default)]
pub struct SweepFailures {
    general: Vec<String>,
    spaces: BTreeMap<SpaceId, Failed>,
}

/// A space's failed steps in one pass.
#[derive(Debug)]
struct Failed {
    name: SpaceName,
    errors: Vec<String>,
    alerts: bool,
}

/// What failed in one space during a pass.
pub struct FailedSpace<'a> {
    pub id: &'a SpaceId,
    pub name: &'a SpaceName,
    pub error: String,
    /// Whether the user hears of it.
    pub alerts: bool,
}

impl SweepFailures {
    /// Record the result of the step `step`.
    pub fn step(&mut self, step: &str, result: Result<()>) {
        let Err(error) = result else {
            return;
        };
        match error.downcast::<SpaceFailures>() {
            Ok(failures) => {
                for failure in failures.0 {
                    let failed = self.spaces.entry(failure.id).or_insert(Failed {
                        name: failure.name,
                        errors: Vec::new(),
                        alerts: false,
                    });
                    failed.alerts |= failure.alerts;
                    failed.errors.push(format!("{step}: {}", failure.error));
                }
            }
            Err(error) => self.general.push(format!("{step}: {error:#}")),
        }
    }

    pub fn into_result(self) -> Result<(), Self> {
        match self.general.is_empty() && self.spaces.is_empty() {
            true => Ok(()),
            false => Err(self),
        }
    }

    /// The failures that concern no space.
    pub fn general(&self) -> Option<String> {
        (!self.general.is_empty()).then(|| self.general.join("; "))
    }

    pub fn spaces(&self) -> impl Iterator<Item = FailedSpace<'_>> {
        (self.spaces.iter()).map(|(id, failed)| FailedSpace {
            id,
            name: &failed.name,
            error: failed.errors.join("; "),
            alerts: failed.alerts,
        })
    }

    /// The failures of the space `id`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn space(&self, id: &SpaceId) -> Option<String> {
        self.spaces.get(id).map(|failed| failed.errors.join("; "))
    }
}

impl fmt::Display for SweepFailures {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let failures: Vec<_> = (self.general.iter().cloned())
            .chain(
                self.spaces()
                    .map(|failed| format!("{}: {}", failed.name, failed.error)),
            )
            .collect();
        f.write_str(&failures.join("; "))
    }
}

/// The failures of the pass before, which repeat on every pass until fixed,
/// so that the log has each once.
#[derive(Debug, Default)]
pub struct LoggedFailures(Option<String>);

impl LoggedFailures {
    /// The failures of a pass with `result` to log: none when they are
    /// those of the pass before.
    pub fn new_failures(&mut self, result: &Result<(), SweepFailures>) -> Option<String> {
        let failed = result.as_ref().err().map(ToString::to_string);
        let repeated = failed == self.0;
        self.0.clone_from(&failed);
        failed.filter(|_| !repeated)
    }
}

#[cfg(test)]
mod tests;
