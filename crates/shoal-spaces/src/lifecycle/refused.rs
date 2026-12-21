//! What a check kept stays, so a refusal ends a started removal while a failure
//! leaves it for a retry.
use std::fmt;

use crate::refusal::Refusal;

#[derive(Debug)]
pub(super) struct Refused(pub(super) String);

impl fmt::Display for Refused {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

pub(super) fn is_refusal(error: &anyhow::Error) -> bool {
    error
        .chain()
        .any(|cause| cause.is::<Refused>() || cause.is::<Refusal>())
}

pub(super) fn as_refusal(error: anyhow::Error) -> anyhow::Error {
    match is_refusal(&error) {
        true => error,
        false => Refused(format!("{error:#}")).into(),
    }
}

#[cfg(test)]
mod tests;
