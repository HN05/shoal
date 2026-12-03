//! A session left at a shell once its agent stopped to continue there, and
//! the restore Shoal types into it.
use std::{ffi::OsString, path::Path};

use anyhow::{Context as _, Result};
use tokio::process::Command;

use super::{is_instance, send_keys};
use crate::{
    env::Environment,
    sessions::{
        Origin,
        zmx::{Fields, field, find, list, ownership_lock, state_digest},
    },
    subprocess::Run,
    terminal::typed::Typed,
    tools::Tool,
};

/// Names the state directory whose rerun the session waits for. A session
/// keeps it only from the stop until the rerun types into it.
const AWAITS_RERUN: &str = "shoal.rerun";

/// Label `session` as waiting at a shell for a rerun from `state`.
pub(super) async fn mark_awaiting(state: &Path, session: &str, env: &Environment) -> Result<bool> {
    let label = format!("{AWAITS_RERUN}={}", state_digest(state)?);
    let _server = ownership_lock(env).await?;
    set_label(session, &label).await?;
    Ok(true)
}

/// Type `argv` with `env` into `place`'s session while it waits for a rerun
/// from `state`, for a process that inherited `inherited`. The session ends
/// once what it starts ends, as a session Shoal starts does. Returns whether
/// it typed.
pub(super) async fn rerun_awaited(
    state: &Path,
    place: &Origin,
    argv: &[OsString],
    env: &[(&str, String)],
    inherited: &Environment,
) -> Result<bool> {
    let digest = state_digest(state)?;
    let _server = ownership_lock(inherited).await?;
    let sessions = list().await?;
    let awaits = find(&sessions, place.id())?
        .is_some_and(|fields| is_instance(fields, place) && awaits_rerun(fields, &digest));
    if !awaits {
        return Ok(false);
    }
    // Cleared first, so a failure leaves no label that types into an agent.
    set_label(place.id(), &format!("{AWAITS_RERUN}=")).await?;
    let typed = Typed::ending_shell(state, argv, env)?;
    send_keys(place.id(), typed.text()).await?;
    typed.hand_over()?;
    Ok(true)
}

/// Whether the session with `fields` waits for a rerun from the state
/// directory whose digest is `digest`.
fn awaits_rerun(fields: &Fields, digest: &str) -> bool {
    field(fields, AWAITS_RERUN) == Some(digest)
}

/// Set `label`, or with an empty value remove it, on `session`.
async fn set_label(session: &str, label: &str) -> Result<()> {
    let mut set = Command::new(Tool::Zmx.program());
    crate::env::hand_down(set.as_std_mut());
    set.args(["set", session, label]);
    Run::new(set)
        .checked()
        .await
        .context("label the zmx session")?;
    Ok(())
}

#[cfg(test)]
mod tests;
