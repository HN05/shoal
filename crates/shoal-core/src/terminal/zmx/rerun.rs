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

/// Names the state directory whose rerun the session waits for, and the
/// shell that waits, as `<digest>:<pid>`. A session keeps it only from the
/// stop until the rerun types into it.
const AWAITS_RERUN: &str = "shoal.rerun";

/// Label `session` as waiting for a rerun from `state` at the shell this
/// process, which inherited `env`, becomes, which keeps its process ID.
pub(super) async fn mark_awaiting(state: &Path, session: &str, env: &Environment) -> Result<bool> {
    let label = format!(
        "{AWAITS_RERUN}={}:{}",
        state_digest(state)?,
        std::process::id()
    );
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
    let shell = find(&sessions, place.id())?
        .filter(|fields| is_instance(fields, place))
        .and_then(|fields| waiting_shell(fields, &digest));
    if !shell.is_some_and(at_prompt) {
        return Ok(false);
    }
    // Cleared first, so a failure leaves no label that types into an agent.
    set_label(place.id(), &format!("{AWAITS_RERUN}=")).await?;
    let typed = Typed::ending_shell(state, argv, env)?;
    send_keys(place.id(), typed.text()).await?;
    typed.hand_over()?;
    Ok(true)
}

/// The shell that waits in the session with `fields` for a rerun from the
/// state directory whose digest is `digest`, if one does.
fn waiting_shell(fields: &Fields, digest: &str) -> Option<u32> {
    let (marked, shell) = field(fields, AWAITS_RERUN)?.split_once(':')?;
    (marked == digest).then(|| shell.parse().ok()).flatten()
}

/// Whether `shell` is back at its prompt: nothing runs in the foreground of
/// its terminal but the shell, so typing reaches it and no program the user
/// started there.
fn at_prompt(shell: u32) -> bool {
    crate::process::identity::details::foreground_group(shell)
        .is_ok_and(|group| group == Some(shell))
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
