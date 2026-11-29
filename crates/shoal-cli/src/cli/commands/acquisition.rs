//! How the CLI shows an acquisition's outcome, and its queued wait.
use anyhow::Result;

use super::{EXIT_BUSY, approvals};
use crate::client::output::acquisition::NotAcquired;
use crate::{
    cli::{
        context::{CommandContext, Context},
        leaf::Prints,
        output::Style,
    },
    client::leases::{Acquisition, Leased, retry},
};

pub(super) trait Finish<T> {
    /// Every acquisition shares how approvals, refusal codes and exit status
    /// show; its caller supplies the payload and what busy capacity adds.
    fn finish<C: Prints<NotAcquired>>(
        self,
        ctx: &CommandContext<C>,
        acquired: impl FnOnce(T) -> Result<()>,
        busy: impl FnOnce(NotAcquired) -> NotAcquired,
    ) -> Result<i32>;
}

impl<T: Leased> Finish<T> for Acquisition<T> {
    fn finish<C: Prints<NotAcquired>>(
        self,
        ctx: &CommandContext<C>,
        acquired: impl FnOnce(T) -> Result<()>,
        busy: impl FnOnce(NotAcquired) -> NotAcquired,
    ) -> Result<i32> {
        let refusal = self.refusal();
        match self {
            Self::Acquired(value) => {
                acquired(value)?;
                Ok(0)
            }
            Self::ApprovalPending(request) | Self::ApprovalDenied(request) => {
                approvals::declined(ctx, &request)
            }
            Self::Busy(message) => {
                let refused = busy(NotAcquired::busy(refusal, &message));
                ctx.emit_styled(Style::Warning, &message, refused)?;
                Ok(EXIT_BUSY)
            }
        }
    }
}

/// Attempt once, or wait in the queue with elapsed-time feedback on a terminal.
pub(super) async fn obtain<T>(
    ctx: &Context,
    subject: &str,
    queue: bool,
    attempt: impl AsyncFnMut() -> Result<Acquisition<T>>,
) -> Result<Acquisition<T>> {
    if queue {
        let message = format!("Waiting for {subject}");
        ctx.progress(&message, retry(true, attempt)).await
    } else {
        retry(false, attempt).await
    }
}
