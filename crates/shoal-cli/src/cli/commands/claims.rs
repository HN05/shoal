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
/// sends it again shared; a caller without one fails naming `--yes`.
pub(super) async fn claimed<T>(
    ctx: &Context,
    claim: Claim,
    mut send: impl AsyncFnMut(Claim) -> Result<T>,
) -> Result<T> {
    let error = match send(claim).await {
        Err(error) if claim.is_sole() && refuses_claim(&error) => error,
        sent => return sent,
    };
    ensure!(
        ui::confirm(ctx, &format!("{error:#}"), "--yes")?,
        "canceled"
    );
    send(Claim::Shared).await
}

fn refuses_claim(error: &anyhow::Error) -> bool {
    (error.downcast_ref::<RemoteError>())
        .is_some_and(|remote| remote.code == ErrorCode::IssueWorked)
}
