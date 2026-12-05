use std::fs::File;

use rustix::termios::{OptionalActions, tcsetattr};

use super::*;
use crate::{
    process::identity::details::foreground_group,
    test_support::{Pty, control_terminal_on_stdin},
};

#[test]
fn a_terminal_takes_lines_until_a_line_editor_reads_keys() {
    let Pty {
        master: _master,
        slave,
        device,
    } = Pty::open();
    assert_eq!(canonical(&device), Some(true));
    let mut settings = tcgetattr(&slave).unwrap();
    settings.local_modes -= LocalModes::ICANON | LocalModes::ECHO;
    tcsetattr(&slave, OptionalActions::Now, &settings).unwrap();
    assert_eq!(canonical(&device), Some(false));
}

#[test]
fn a_missing_terminal_has_no_mode() {
    assert_eq!(canonical(Path::new("/dev/shoal-no-such-tty")), None);
}

/// A `sleep` that leads a session of its own, controlling `terminal` when
/// one is given.
fn session_leader(terminal: Option<&File>) -> std::process::Child {
    use std::os::unix::process::CommandExt;
    let mut command = std::process::Command::new("sleep");
    command.arg("300");
    // SAFETY: the hooks make only direct system calls.
    unsafe {
        if let Some(terminal) = terminal {
            command.stdin(terminal.try_clone().unwrap());
            command.pre_exec(control_terminal_on_stdin);
        } else {
            command.pre_exec(|| rustix::process::setsid().map(drop).map_err(Into::into));
        }
    }
    command.spawn().unwrap()
}

#[test]
fn a_process_runs_on_the_terminal_it_controls() {
    let Pty {
        master: _master,
        slave,
        device,
    } = Pty::open();
    let mut leader = session_leader(Some(&slave));
    let mut detached = session_leader(None);

    let found = (of(leader.id()), of(detached.id()));
    let groups = (
        foreground_group(leader.id()).unwrap(),
        foreground_group(detached.id()).unwrap(),
    );
    for child in [&mut leader, &mut detached] {
        child.kill().unwrap();
        child.wait().unwrap();
    }

    assert_eq!(found, (Some(device), None));
    assert_eq!(groups, (Some(leader.id()), None));
}
