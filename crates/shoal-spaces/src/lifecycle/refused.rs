//! A removal's check that keeps the space, as opposed to a failure to carry
//! the removal out. What a check kept stays, so a refusal ends a started
//! removal while a failure leaves it for a retry.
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

/// Whether a check refused the removal that failed with `error`: a
/// [`Refused`] or a request's [`Refusal`] anywhere in its chain, as in the
/// removal of a space below.
pub(super) fn is_refusal(error: &anyhow::Error) -> bool {
    error
        .chain()
        .any(|cause| cause.is::<Refused>() || cause.is::<Refusal>())
}

/// `error`, from a check whose every error refuses, as a refusal.
pub(super) fn as_refusal(error: anyhow::Error) -> anyhow::Error {
    match is_refusal(&error) {
        true => error,
        false => Refused(format!("{error:#}")).into(),
    }
}

#[cfg(test)]
mod tests;
