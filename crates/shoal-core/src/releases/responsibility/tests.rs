use std::{
    ffi::CString,
    os::unix::ffi::OsStringExt,
    time::{Duration, Instant},
};

use rustix::process::{Pid, RawPid, Signal, WaitOptions, kill_process, waitpid};

use super::macos::{Attributes, Image};
use crate::{env, process::executable::Invoked, releases::Replacement};

unsafe extern "C" {
    fn responsibility_get_pid_responsible_for_pid(pid: RawPid) -> RawPid;
}

#[test]
fn image_runs_the_replacement_with_its_variables_marked_as_claimed() {
    let program = std::env::current_exe().unwrap();
    let invoked = Invoked::at(program.clone());
    let replacement = Replacement::of(None, program.clone(), &invoked).unwrap();
    let inherited = [("KEPT", "1"), (env::RELEASE_INVOKED, "/stale")];
    let image = Image::of(&replacement, &inherited.into_iter().collect()).unwrap();
    let invoked = format!("{}={}", env::RELEASE_INVOKED, program.display());

    assert_eq!(
        image.program.as_bytes(),
        program.into_os_string().into_vec()
    );
    let args: Vec<_> = std::env::args_os().map(OsStringExt::into_vec).collect();
    let image_args: Vec<_> = image
        .args
        .iter()
        .map(|arg| arg.as_bytes().to_vec())
        .collect();
    assert_eq!(image_args, args);
    let marker = format!("{}=1", env::RESPONSIBILITY_CLAIMED);
    assert_eq!(image.vars.last().unwrap().to_str().unwrap(), marker);
    let vars: Vec<_> = (image.vars.iter())
        .map(|var| var.to_str().unwrap())
        .collect();
    assert!(vars.contains(&invoked.as_str()), "{vars:?}");
    assert!(!vars.contains(&"SHOAL_RELEASE_INVOKED=/stale"), "{vars:?}");
    assert!(vars.contains(&"KEPT=1"), "{vars:?}");
}

#[test]
fn disclaimed_process_is_responsible_for_what_it_starts() {
    // The inner shell stops itself, so both stay until `end` kills them.
    let shell = Image {
        program: CString::new("/bin/sh").unwrap(),
        args: ["sh", "-c", "/bin/sh -c 'kill -STOP $$'; :"]
            .map(|arg| CString::new(arg).unwrap())
            .into(),
        vars: vec![],
    };
    let pid = Attributes::disclaiming(0).unwrap().spawn(&shell).unwrap();
    let child = child_of(pid);
    // SAFETY: the lookup only reads the kernel's record of `child`.
    let responsible =
        child.map(|child| unsafe { responsibility_get_pid_responsible_for_pid(child) });
    end(child.into_iter().chain([pid]));

    assert_eq!(responsible, Some(pid));
}

/// The first process `parent` starts, waiting as long as a slow machine could need.
fn child_of(parent: RawPid) -> Option<RawPid> {
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        let output = std::process::Command::new("pgrep")
            .args(["-P", &parent.to_string()])
            .output()
            .ok()?;
        let found = String::from_utf8_lossy(&output.stdout)
            .lines()
            .find_map(|line| line.trim().parse().ok());
        if found.is_some() {
            return found;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

/// Kill the test's processes, children first so none outlives its parent,
/// and reap the outer shell. SIGKILL ends a stopped process too.
fn end(pids: impl IntoIterator<Item = RawPid>) {
    // Each pid is a process this test started that has not been reaped, so
    // it names no other process.
    for pid in pids.into_iter().filter_map(Pid::from_raw) {
        let _ = kill_process(pid, Signal::KILL);
        let _ = waitpid(Some(pid), WaitOptions::empty());
    }
}
