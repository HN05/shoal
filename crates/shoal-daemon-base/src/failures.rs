use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use std::{collections::BTreeMap, fmt};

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
    pub fn push(&mut self, id: &SpaceId, name: &SpaceName, error: &anyhow::Error) {
        self.record(id, name, error, true);
    }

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

#[derive(Debug, Default)]
pub struct SweepFailures {
    general: Vec<String>,
    spaces: BTreeMap<SpaceId, Failed>,
}

#[derive(Debug)]
struct Failed {
    name: SpaceName,
    errors: Vec<String>,
    alerts: bool,
}

pub struct FailedSpace<'a> {
    pub id: &'a SpaceId,
    pub name: &'a SpaceName,
    pub error: String,
    pub alerts: bool,
}

impl SweepFailures {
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

#[derive(Debug, Default)]
pub struct LoggedFailures(Option<String>);

impl LoggedFailures {
    pub fn new_failures(&mut self, result: &Result<(), SweepFailures>) -> Option<String> {
        let failed = result.as_ref().err().map(ToString::to_string);
        let repeated = failed == self.0;
        self.0.clone_from(&failed);
        failed.filter(|_| !repeated)
    }
}

#[cfg(test)]
mod tests;
