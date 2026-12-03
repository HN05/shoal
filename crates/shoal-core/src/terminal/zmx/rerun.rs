//! A session left at a shell once its agent stopped to continue there, and
//! the restore Shoal types into it.
use std::{ffi::OsString, path::Path, time::Duration};

use anyhow::{Context as _, Result};
use tokio::process::Command;

use super::{is_instance, send_keys};
use crate::{
    env::Environment,
    process::{
        identity::details::{arguments, foreground_group},
        tty,
    },
    sessions::{
        Origin,
        zmx::{CREATED, Fields, field, find, list, ownership_lock, state_digest},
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
    set_labels(session, &[label]).await?;
    Ok(true)
}

/// Type `argv` with `env` into `place`'s session while its shell waits for
/// a rerun from `state`, for a process that inherited `inherited`. The
/// session ends once what it starts ends, as a session Shoal starts does. A
/// session whose shell runs something else is the user's from then on.
/// Returns whether it typed.
pub(super) async fn rerun_awaited(
    state: &Path,
    place: &Origin,
    argv: &[OsString],
    env: &[(&str, String)],
    inherited: &Environment,
) -> Result<bool> {
    let digest = state_digest(state)?;
    let Some(shell) = marked_shell(place, &digest).await? else {
        return Ok(false);
    };
    let ready = shell_ready(shell).await;
    let _server = ownership_lock(inherited).await?;
    // Another rerun may have taken the session meanwhile.
    if marked_shell(place, &digest).await? != Some(shell) {
        return Ok(false);
    }
    if !ready || !waits_at_prompt(shell) {
        hand_to_user(place.id()).await?;
        return Ok(false);
    }
    // Cleared first, so a failure leaves no label that types into an agent.
    set_labels(place.id(), &[format!("{AWAITS_RERUN}=")]).await?;
    let typed = Typed::ending_shell(state, argv, env)?;
    send_keys(place.id(), typed.text()).await?;
    typed.hand_over()?;
    Ok(true)
}

/// The shell marked as waiting in `place`'s session for a rerun from the
/// state directory whose digest is `digest`, while zmx keeps that session.
async fn marked_shell(place: &Origin, digest: &str) -> Result<Option<u32>> {
    let sessions = list().await?;
    Ok(find(&sessions, place.id())?
        .filter(|fields| is_instance(fields, place))
        .and_then(|fields| waiting_shell(fields, digest)))
}

/// The shell that waits in the session with `fields` for a rerun from the
/// state directory whose digest is `digest`, if one does.
fn waiting_shell(fields: &Fields, digest: &str) -> Option<u32> {
    let (marked, shell) = field(fields, AWAITS_RERUN)?.split_once(':')?;
    (marked == digest).then(|| shell.parse().ok()).flatten()
}

/// Whether `shell` comes to wait at its prompt within [`SHELL_LIMIT`]: the
/// wrapper that marked the session becomes it only once it has finished.
async fn shell_ready(shell: u32) -> bool {
    let wait = async {
        while !waits_at_prompt(shell) {
            tokio::time::sleep(SHELL_POLL).await;
        }
    };
    tokio::time::timeout(SHELL_LIMIT, wait).await.is_ok()
}

/// How long a rerun waits for the marked process to become the waiting
/// shell; past it the session is the user's.
const SHELL_LIMIT: Duration = Duration::from_secs(5);
const SHELL_POLL: Duration = Duration::from_millis(50);

/// Whether `shell` is still the login shell the wrapper left, and back at
/// its prompt: nothing runs in the foreground of its terminal but the
/// shell, whose line editor reads the terminal. A program the user ran
/// there, or replaced the shell with, keeps the session from the rerun.
fn waits_at_prompt(shell: u32) -> bool {
    let in_foreground = foreground_group(shell).is_ok_and(|group| group == Some(shell));
    in_foreground
        && arguments(shell).is_some_and(|arguments| is_login_shell(&arguments))
        && line_editor_reads(shell)
}

/// Whether a line editor reads `shell`'s terminal key by key, as a shell's
/// does at its prompt. A builtin such as `read` takes whole lines instead.
fn line_editor_reads(shell: u32) -> bool {
    tty::of(shell).and_then(|terminal| tty::canonical(&terminal)) == Some(false)
}

/// Whether `arguments` are those of the login shell the wrapper becomes:
/// the user's shell with `-l` alone.
fn is_login_shell(arguments: &[OsString]) -> bool {
    matches!(arguments, [program, flag]
        if flag == "-l" && program.to_str().is_some_and(crate::shell::is_shell))
}

/// Leave the session to the user: Shoal no longer closes it as one it
/// created, and no rerun types into it.
async fn hand_to_user(session: &str) -> Result<()> {
    let created = CREATED.split_once('=').map_or(CREATED, |(key, _)| key);
    set_labels(
        session,
        &[format!("{created}="), format!("{AWAITS_RERUN}=")],
    )
    .await
}

/// Set `labels`, or with an empty value remove each, on `session`.
async fn set_labels(session: &str, labels: &[String]) -> Result<()> {
    let mut set = Command::new(Tool::Zmx.program());
    crate::env::hand_down(set.as_std_mut());
    set.args(["set", session]).args(labels);
    Run::new(set)
        .checked()
        .await
        .context("label the zmx session")?;
    Ok(())
}

#[cfg(test)]
mod tests;
