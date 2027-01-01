//! Names the step a test's child process hangs in, which its parent, seeing
//! only that the child has not exited, cannot tell.
use std::{
    process::{Command, Stdio},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::Duration,
};

use super::stalls::HangGuard;

/// The step this process has reached. Once `limit` of responsive time has
/// passed, it prints that step and this process's descendants, then every
/// later step. It ends nothing: the parent's guard does.
pub struct Steps(Arc<Mutex<State>>);

struct State {
    step: &'static str,
    overdue: bool,
}

impl Steps {
    /// Watches until the process exits, so that a hang after the last step,
    /// as in a runtime's shutdown, is reported too.
    pub fn watch(limit: Duration, first: &'static str) -> Self {
        let steps = Self::at(first);
        let state = steps.0.clone();
        // A hang may block the runtime's threads, and a guard on them with it.
        thread::spawn(move || {
            let guard = HangGuard::start(limit);
            while !guard.expired() {
                thread::sleep(guard.remaining());
            }
            {
                let mut state = lock(&state);
                state.overdue = true;
                eprintln!("still at step after {limit:?}: {}", state.step);
            }
            eprintln!("descendants: {}", descendants());
        });
        steps
    }

    pub fn unwatched() -> Self {
        Self::at("unwatched")
    }

    fn at(step: &'static str) -> Self {
        let overdue = false;
        Self(Arc::new(Mutex::new(State { step, overdue })))
    }

    pub fn reach(&self, step: &'static str) {
        let mut state = lock(&self.0);
        state.step = step;
        if state.overdue {
            eprintln!("later reached step: {step}");
        }
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn descendants() -> String {
    let ps = Command::new("ps")
        .args(["-A", "-o", "pid=,ppid=,pgid=,stat=,comm="])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn();
    let ps = match ps {
        Ok(ps) => ps,
        Err(error) => return format!("ps could not run: {error}"),
    };
    let ps_pid = ps.id();
    match ps.wait_with_output() {
        Ok(output) => {
            let listing = String::from_utf8_lossy(&output.stdout);
            let rows = below(std::process::id(), ps_pid, &listing);
            format!("[{}]", rows.join("; "))
        }
        Err(error) => format!("ps could not list them: {error}"),
    }
}

/// The rows of `listing` below `root`, without `lister`.
fn below(root: u32, lister: u32, listing: &str) -> Vec<&str> {
    let mut rest: Vec<(u32, u32, &str)> = (listing.lines())
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let (pid, parent) = (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?);
            (pid != lister).then_some((pid, parent, line.trim()))
        })
        .collect();
    let (mut parents, mut found) = (vec![root], Vec::new());
    while let Some(of) = parents.pop() {
        let (children, others): (Vec<_>, Vec<_>) =
            rest.into_iter().partition(|(_, parent, _)| *parent == of);
        rest = others;
        for (pid, _, row) in children {
            parents.push(pid);
            found.push(row);
        }
    }
    found
}

#[cfg(test)]
mod tests;
