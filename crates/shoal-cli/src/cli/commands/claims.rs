//! Confirming a command that takes on an issue other spaces work, as
//! `docs/design/links.md` says.
use anyhow::{Result, ensure};
use shoal_protocol::links::issue::Claim;

use crate::{
    cli::{context::Context, ui},
    protocol::{ErrorCode, RemoteError},
};

/// What `send` answers with `claim`. Where the daemon refuses a sole claim
/// because other spaces work the issue, a terminal confirms it and `send`
/// sends it again shared; a caller without one gets the refusal, naming
/// `--yes`.
pub(super) async fn claimed<T>(
    ctx: &Context,
    claim: Claim,
    mut send: impl AsyncFnMut(Claim) -> Result<T>,
) -> Result<T> {
    let refusal = match send(claim).await {
        Err(error) if claim.is_sole() => match refused_claim(&error) {
            Some(refusal) => refusal,
            None => return Err(error),
        },
        sent => return sent,
    };
    if !ctx.interactive() {
        return Err(unconfirmed(refusal).into());
    }
    ensure!(ui::confirm(ctx, &refusal.message, "--yes")?, "canceled");
    send(Claim::Shared).await
}

/// The daemon's refusal in `error` of a claim of an issue other spaces work.
fn refused_claim(error: &anyhow::Error) -> Option<RemoteError> {
    let remote = error.downcast_ref::<RemoteError>()?;
    (remote.code == ErrorCode::IssueWorked).then(|| RemoteError {
        code: remote.code.clone(),
        message: remote.message.clone(),
    })
}

/// `refusal` as a caller without a terminal reads it, under its own code.
fn unconfirmed(refusal: RemoteError) -> RemoteError {
    RemoteError {
        message: format!("{}; pass --yes to assign it anyway", refusal.message),
        ..refusal
    }
}

#[cfg(test)]
mod tests;
