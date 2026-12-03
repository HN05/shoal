//! The terminal a tracked command or a demo's command runs in, handed to it as
//! its foreground job and restored when it exits.
use crate::env::Environment;
use std::{
    io::{IsTerminal, Write},
    os::{
        fd::{AsFd, AsRawFd},
        unix::fs::OpenOptionsExt,
    },
    process::ExitStatus,
};

use anyhow::{Context, Result, ensure};
use tokio::process::Command;

/// Restore foreground ownership, OS settings and shell input modes on exit.
pub struct Terminal {
    previous_group: i32,
    previous_settings: libc::termios,
    previous_handler: Option<libc::sighandler_t>,
    output: Option<std::fs::File>,
}

impl Terminal {
    /// Capture before launching a child. Background hooks skip the terminal;
    /// tracked commands require foreground ownership when stdin is a terminal.
    /// The terminal of this process, which inherited `env`.
    pub fn capture(require_foreground: bool, env: &Environment) -> Result<Option<Self>> {
        if !std::io::stdin().is_terminal() {
            return Ok(None);
        }
        // SAFETY: tcgetpgrp/getpgrp inspect the calling process and stdin.
        let previous_group = unsafe { libc::tcgetpgrp(libc::STDIN_FILENO) };
        if previous_group != unsafe { libc::getpgrp() } {
            ensure!(
                !require_foreground,
                "cannot hand the terminal to a command unless shoal is a foreground terminal job"
            );
            return Ok(None);
        }
        let mut settings = std::mem::MaybeUninit::uninit();
        // SAFETY: tcgetattr initializes settings on success.
        if unsafe { libc::tcgetattr(libc::STDIN_FILENO, settings.as_mut_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error()).context("capture terminal settings");
        }
        Ok(Some(Self {
            previous_group,
            previous_settings: unsafe { settings.assume_init() },
            previous_handler: None,
            output: Self::input_mode_output(env),
        }))
    }

    /// Have `command`, spawned in a process group of its own, take this
    /// terminal for its group before it runs, as a shell's child does. A
    /// command that reads or configures the terminal from the background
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
        // SAFETY: stdin is our foreground terminal, captured before launch.
        ensure!(
            unsafe { libc::tcsetpgrp(libc::STDIN_FILENO, group) } == 0,
            "cannot hand terminal to command"
        );
        Ok(())
    }
}

/// Make this process's group the foreground of the terminal on its standard
/// input, as a new child does before exec. With SIGTTOU blocked, a background
/// group may do so without being stopped.
pub fn take_foreground() {
    // SAFETY: sigset and mask calls touch only this thread's local set and
    // mask; tcsetpgrp names this process's own group.
    unsafe {
        let mut blocked = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
        let mut previous = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
        libc::sigemptyset(blocked.as_mut_ptr());
        libc::sigaddset(blocked.as_mut_ptr(), libc::SIGTTOU);
        libc::sigprocmask(libc::SIG_BLOCK, blocked.as_ptr(), previous.as_mut_ptr());
        libc::tcsetpgrp(libc::STDIN_FILENO, libc::getpgrp());
        libc::sigprocmask(libc::SIG_SETMASK, previous.as_ptr(), std::ptr::null_mut());
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // SAFETY: ignore SIGTTOU while reclaiming our terminal from the child's
        // foreground group. TCSANOW restores settings without discarding input
        // or waiting indefinitely for output to drain.
        unsafe {
            let previous_handler = libc::signal(libc::SIGTTOU, libc::SIG_IGN);
            libc::tcsetpgrp(libc::STDIN_FILENO, self.previous_group);
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.previous_settings);
            if self.previous_handler.is_some() {
                self.reset_input_modes();
            }
            libc::signal(
                libc::SIGTTOU,
                self.previous_handler.unwrap_or(previous_handler),
            );
        }
    }
}

impl Terminal {
    /// Whether the terminal takes escape sequences: its `TERM` names a
    /// terminal other than `dumb`, and its output opened.
    pub fn takes_escapes(&self) -> bool {
        self.output.is_some()
    }

    /// Where to reset the input modes of the terminal `TERM` in `env`
    /// names, unless it has none.
    fn input_mode_output(env: &Environment) -> Option<std::fs::File> {
        let term = env.var_os("TERM")?;
        if term.is_empty() || term == "dumb" {
            return None;
        }
        // Use the controlling terminal even when both output streams are
        // redirected. Cleanup must neither enter a pipe nor block on output,
        // and inability to open the output must not prevent command launch.
        std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK)
            .open("/dev/tty")
            .ok()
    }

    fn reset_input_modes(&mut self) {
        let Some(output) = &mut self.output else {
            return;
        };
        reset_input_modes_on(output);
    }
}

/// Clear the screen and scrollback of the terminal a demo starts in, which
/// shows how its host started the wrapper, so the user sees only the demo.
pub fn clear_terminal() {
    let mut stdout = std::io::stdout();
    if stdout.is_terminal() {
        let _ = stdout
            .write_all(b"\x1b[H\x1b[2J\x1b[3J")
            .and_then(|()| stdout.flush());
    }
}

/// Run `command` in this process's terminal as its foreground job, then
/// restore the terminal's foreground group, OS settings and emulator input
/// modes, whatever the command left.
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
    // SAFETY: signals only the process group spawned above.
    unsafe {
        libc::kill(-group, libc::SIGCONT);
    }
    let status = child.wait().await?;
    drop(terminal);
    Ok(status)
}

/// Reset emulator input modes after a terminal owner returns control to the shell.
pub(crate) fn reset_input_modes(env: &Environment) {
    let Some(term) = Terminal::input_mode_output(env) else {
        return;
    };
    let mut output = term;
    reset_input_modes_on(&mut output);
}

/// The columns of the terminal `fd` writes to, or `None` when it is not one.
pub fn terminal_width(fd: impl AsFd) -> Option<usize> {
    terminal_size(fd).map(|(_, columns)| usize::from(columns))
}

/// The rows and columns of the terminal `fd` writes to, or `None` when it
/// is not one.
pub fn terminal_size(fd: impl AsFd) -> Option<(u16, u16)> {
    let mut size = libc::winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: TIOCGWINSZ writes one winsize into `size` for an open descriptor.
    let status = unsafe {
        libc::ioctl(
            fd.as_fd().as_raw_fd(),
            libc::TIOCGWINSZ as _,
            &mut size as *mut libc::winsize,
        )
    };
    (status == 0 && size.ws_col > 0).then_some((size.ws_row, size.ws_col))
}

/// What switches off the emulator input modes an interrupted TUI may leave,
/// which termios cannot undo: mouse tracking and its encodings, focus and
/// paste reports, application cursor keys and keypad, and keyboard
/// protocols. It avoids a full terminal reset, which would clear the user's
/// scrollback and other terminal settings.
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
