use std::{future::Future, time::Duration};

use anyhow::Result;
use backon::{ExponentialBuilder, Retryable};

fn resends() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_times(3)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Resend {
    Never,
    Unreceived,
    Always,
}

#[derive(Debug)]
pub(crate) enum Transient {
    Unsent(String),
    Interrupted(String),
    Busy(String),
}

impl std::fmt::Display for Transient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::Unsent(message) | Self::Interrupted(message) | Self::Busy(message)) = self;
        f.write_str(message)
    }
}

impl std::error::Error for Transient {}

impl Transient {
    /// Only 429 and 503 say the request was not acted on; a proxy may answer
    /// another 5xx after the forge did.
    pub(crate) fn from_status(status: u16, message: String) -> Option<Self> {
        match status {
            429 | 503 => Some(Self::Busy(message)),
            500..600 => Some(Self::Interrupted(message)),
            _ => None,
        }
    }
}

impl Resend {
    fn allows(self, error: &anyhow::Error) -> bool {
        match error.downcast_ref::<Transient>() {
            Some(Transient::Unsent(_) | Transient::Busy(_)) => self != Self::Never,
            Some(Transient::Interrupted(_)) => self == Self::Always,
            None => false,
        }
    }
}

pub(crate) async fn resending<T, F, Fut>(resend: Resend, send: F) -> Result<T>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T>>,
{
    send.retry(resends())
        .when(|error| resend.allows(error))
        .await
}

#[cfg(test)]
mod tests;
