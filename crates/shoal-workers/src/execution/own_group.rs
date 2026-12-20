use std::io::IsTerminal;

use anyhow::{Context, Result};
use rustix::process::Pid;

use shoal_core::execution::take_foreground;

/// Dropping it gives the terminal back to the starter's group when this process
/// took it from that group.
pub(super) struct OwnGroup {
    returns_terminal_to: Option<Pid>,
}

impl OwnGroup {
    /// Leads a group of its own unless this process already leads one, and
    /// keeps the terminal on standard input when its starter's group held it.
    pub(super) fn lead() -> Result<Self> {
        let starter = rustix::process::getpgrp();
        if starter == rustix::process::getpid() {
            return Ok(Self {
                returns_terminal_to: None,
            });
        }
        let foreground = std::io::stdin().is_terminal()
            && rustix::termios::tcgetpgrp(std::io::stdin()).is_ok_and(|group| group == starter);
        // This process leads no group, so it leads no session, which setpgid
        // would refuse to move.
        rustix::process::setpgid(None, None).context("leave the starter's process group")?;
        if foreground {
            take_foreground();
        }
        Ok(Self {
            returns_terminal_to: foreground.then_some(starter),
        })
    }
}

impl Drop for OwnGroup {
    fn drop(&mut self) {
        let Some(group) = self.returns_terminal_to else {
            return;
        };
        // SAFETY: ignore SIGTTOU while handing this terminal back from this
        // process's group, which may be in the background by now.
        let previous = unsafe { libc::signal(libc::SIGTTOU, libc::SIG_IGN) };
        let _ = rustix::termios::tcsetpgrp(std::io::stdin(), group);
        // SAFETY: restores the disposition that the call above replaced.
        unsafe { libc::signal(libc::SIGTTOU, previous) };
    }
}
