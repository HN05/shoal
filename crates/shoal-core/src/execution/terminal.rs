use crate::env::Environment;
use std::{
    io::{IsTerminal, Write},
    os::fd::AsFd,
    process::ExitStatus,
};

use anyhow::{Context, Result, ensure};
use rustix::{
    fs::{Mode, OFlags},
    process::{Pid, Signal, getpgrp, kill_process_group},
    stdio::stdin,
    termios::{OptionalActions, Termios, tcgetattr, tcgetpgrp, tcgetwinsize, tcsetattr, tcsetpgrp},
};
use tokio::process::Command;

pub struct Terminal {
    previous_group: Pid,
    previous_settings: Termios,
    previous_handler: Option<libc::sighandler_t>,
    output: Option<std::fs::File>,
}

impl Terminal {
    pub fn capture(require_foreground: bool, env: &Environment) -> Result<Option<Self>> {
        if !std::io::stdin().is_terminal() {
            return Ok(None);
        }
        let foreground = tcgetpgrp(stdin()).ok().filter(|group| *group == getpgrp());
        let Some(previous_group) = foreground else {
            ensure!(
                !require_foreground,
                "cannot hand the terminal to a command unless shoal is a foreground terminal job"
            );
            return Ok(None);
        };
        Ok(Some(Self {
            previous_group,
            previous_settings: tcgetattr(stdin()).context("capture terminal settings")?,
            previous_handler: None,
            output: Self::input_mode_output(env),
        }))
    }

    /// The command takes the terminal before it runs, as a shell's child
    /// does. A command that reads or configures the terminal from the background
    /// stops on SIGTTIN or SIGTTOU, and that stop can follow the SIGCONT
    /// sent after [`Terminal::give_to`], leaving it stopped in the
    /// foreground. A child whose standard input is another file keeps
    /// waiting for `give_to`.
    pub fn hand_over_at_start(&self, command: &mut Command) {
        // SAFETY: the hook makes only async-signal-safe calls.
        unsafe {
            command.pre_exec(|| {
                take_foreground();
                Ok(())
            });
        }
    }

    pub fn give_to(&mut self, group: i32) -> Result<()> {
        // Ignore SIGTTOU only after spawning, so the child keeps normal job
        // control while the wrapper can reclaim the terminal from background.
        self.previous_handler = Some(unsafe { libc::signal(libc::SIGTTOU, libc::SIG_IGN) });
        let group = Pid::from_raw(group).context("invalid process group")?;
        tcsetpgrp(stdin(), group).context("cannot hand terminal to command")
    }
}

/// With SIGTTOU blocked, a background group may take the foreground without
/// being stopped.
pub fn take_foreground() {
    let mut blocked = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
    let mut previous = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
    // SAFETY: sigset and mask calls touch only this thread's local set and
    // mask.
    unsafe {
        libc::sigemptyset(blocked.as_mut_ptr());
        libc::sigaddset(blocked.as_mut_ptr(), libc::SIGTTOU);
        libc::sigprocmask(libc::SIG_BLOCK, blocked.as_ptr(), previous.as_mut_ptr());
    }
    // A child that cannot take the terminal still runs, as in the background.
    let _ = tcsetpgrp(stdin(), getpgrp());
    // SAFETY: as above; `previous` holds the mask the first call saved.
    unsafe {
        libc::sigprocmask(libc::SIG_SETMASK, previous.as_ptr(), std::ptr::null_mut());
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // SAFETY: ignore SIGTTOU while reclaiming our terminal from the child's
        // foreground group.
        let previous_handler = unsafe { libc::signal(libc::SIGTTOU, libc::SIG_IGN) };
        // Restoring is best effort: a terminal that went away has nothing to
        // restore. `Now` restores settings without discarding input or
        // waiting indefinitely for output to drain.
        let _ = tcsetpgrp(stdin(), self.previous_group);
        let _ = tcsetattr(stdin(), OptionalActions::Now, &self.previous_settings);
        if self.previous_handler.is_some() {
            self.reset_input_modes();
        }
        // SAFETY: restores the disposition the first `signal` replaced.
        unsafe {
            libc::signal(
                libc::SIGTTOU,
                self.previous_handler.unwrap_or(previous_handler),
            );
        }
    }
}

impl Terminal {
    pub fn takes_escapes(&self) -> bool {
        self.output.is_some()
    }

    fn input_mode_output(env: &Environment) -> Option<std::fs::File> {
        let term = env.var_os("TERM")?;
        if term.is_empty() || term == "dumb" {
            return None;
        }
        // Use the controlling terminal even when both output streams are
        // redirected. Cleanup must neither enter a pipe nor block on output,
        // and inability to open the output must not prevent command launch.
        let flags = OFlags::WRONLY | OFlags::NOCTTY | OFlags::NONBLOCK | OFlags::CLOEXEC;
        rustix::fs::open("/dev/tty", flags, Mode::empty())
            .ok()
            .map(std::fs::File::from)
    }

    fn reset_input_modes(&mut self) {
        let Some(output) = &mut self.output else {
            return;
        };
        reset_input_modes_on(output);
    }
}

/// The terminal shows how its host started the wrapper, so the user sees only
/// the demo once it is cleared.
pub fn clear_terminal() {
    let mut stdout = std::io::stdout();
    if stdout.is_terminal() {
        let _ = stdout
            .write_all(b"\x1b[H\x1b[2J\x1b[3J")
            .and_then(|()| stdout.flush());
    }
}

pub async fn run_in_terminal(mut command: Command, env: &Environment) -> Result<ExitStatus> {
    let mut terminal = Terminal::capture(false, env)?;
    if let Some(terminal) = &terminal {
        terminal.hand_over_at_start(&mut command);
    }
    let mut child = command.process_group(0).spawn()?;
    let group = child.id().context("command process ID unavailable")? as i32;
    if let Some(terminal) = &mut terminal {
        terminal.give_to(group)?;
    }
    // The command may have stopped on terminal I/O before becoming foreground.
    if let Some(group) = Pid::from_raw(group) {
        let _ = kill_process_group(group, Signal::CONT);
    }
    let status = child.wait().await?;
    drop(terminal);
    Ok(status)
}

pub(crate) fn reset_input_modes(env: &Environment) {
    let Some(term) = Terminal::input_mode_output(env) else {
        return;
    };
    let mut output = term;
    reset_input_modes_on(&mut output);
}

pub fn terminal_width(fd: impl AsFd) -> Option<usize> {
    terminal_size(fd).map(|(_, columns)| usize::from(columns))
}

pub fn terminal_size(fd: impl AsFd) -> Option<(u16, u16)> {
    let size = tcgetwinsize(fd).ok()?;
    (size.ws_col > 0).then_some((size.ws_row, size.ws_col))
}

/// Termios cannot undo the emulator input modes an interrupted TUI may leave.
/// A full terminal reset would clear the user's scrollback and other terminal
/// settings.
pub const INPUT_MODES_RESET: &str = concat!(
    "\x1b[?1000l\x1b[?1002l\x1b[?1003l",
    "\x1b[?1005l\x1b[?1006l\x1b[?1015l\x1b[?1016l",
    "\x1b[?1004l\x1b[?1007l\x1b[?2004l",
    "\x1b[?1l\x1b>\x1b[>4;0m\x1b[=0u",
);

fn reset_input_modes_on(output: &mut std::fs::File) {
    let _ = output.write_all(INPUT_MODES_RESET.as_bytes());
}

#[cfg(test)]
mod tests;
