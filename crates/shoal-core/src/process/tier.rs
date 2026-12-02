//! What each tier gets of the machine, as `docs/design/protection.md` says:
//! its control group's weight on Linux, and the nice value and I/O priority
//! its commands start at on every platform.
use shoal_protocol::executions::Tier;

/// The CPU and I/O weight of `tier`'s control group on Linux, against its
/// siblings: the daemon's service against the work slice, and the agents'
/// slice against their work's.
pub(crate) fn weight(tier: Tier) -> u32 {
    match tier {
        Tier::Daemon | Tier::Agent => 1000,
        Tier::Work => 100,
    }
}

/// The nice value a command of `tier` starts at at least. The daemon's is
/// the default, since only a privileged process goes below it. An agent
/// keeps it too: CPU overload protection leaves niced time out, so a
/// niced agent's load would never stop agents.
fn nice(tier: Tier) -> libc::c_int {
    match tier {
        Tier::Daemon | Tier::Agent => 0,
        Tier::Work => 10,
    }
}

/// Start `command` at `tier`'s priority, which what it starts inherits: at
/// its nice value, unless it would start higher, and the work's on the
/// disk's lowest priority. A priority it cannot set leaves the one it
/// would inherit.
pub fn start_at(command: &mut tokio::process::Command, tier: Tier) {
    let nice = nice(tier);
    let low_io = tier == Tier::Work;
    // SAFETY: the hook makes only async-signal-safe calls and ignores
    // their failures.
    unsafe {
        command.pre_exec(move || {
            raise_nice(nice);
            if low_io {
                lower_io();
            }
            Ok(())
        });
    }
}

/// Raise this process's nice value to `nice`, never lowering a higher one
/// it started with, as from a caller that runs at the work's.
fn raise_nice(nice: libc::c_int) {
    // SAFETY: getpriority and setpriority take no pointers. For this
    // process, getpriority cannot fail, so -1 is its value.
    unsafe {
        if libc::getpriority(libc::PRIO_PROCESS, 0) < nice {
            libc::setpriority(libc::PRIO_PROCESS, 0, nice);
        }
    }
}

/// The ioprio values of Linux's `ioprio_set`, which `libc` lacks.
#[cfg(target_os = "linux")]
mod ioprio {
    pub(super) const WHO_PROCESS: libc::c_int = 1;
    pub(super) const CLASS_SHIFT: libc::c_int = 13;
    pub(super) const CLASS_BEST_EFFORT: libc::c_int = 2;
    pub(super) const CLASS_IDLE: libc::c_int = 3;
    /// The best-effort class's lowest level.
    pub(super) const LOWEST: libc::c_int = 7;
}

/// Put this process's disk access on the best-effort class's lowest level,
/// unless it runs in the idle class, which is lower still. Only the BFQ
/// scheduler orders by it.
#[cfg(target_os = "linux")]
fn lower_io() {
    use ioprio::*;
    // SAFETY: the ioprio syscalls take no pointers.
    unsafe {
        let current = libc::syscall(libc::SYS_ioprio_get, WHO_PROCESS, 0);
        if current >= 0 && current >> CLASS_SHIFT == libc::c_long::from(CLASS_IDLE) {
            return;
        }
        let lowest = (CLASS_BEST_EFFORT << CLASS_SHIFT) | LOWEST;
        libc::syscall(libc::SYS_ioprio_set, WHO_PROCESS, 0, lowest);
    }
}

/// Throttle this process's disk access whenever other processes' access
/// waits, as macOS does for background work.
#[cfg(target_os = "macos")]
fn lower_io() {
    const IOPOL_TYPE_DISK: libc::c_int = 0;
    const IOPOL_SCOPE_PROCESS: libc::c_int = 0;
    const IOPOL_THROTTLE: libc::c_int = 3;
    unsafe extern "C" {
        fn setiopolicy_np(
            iotype: libc::c_int,
            scope: libc::c_int,
            policy: libc::c_int,
        ) -> libc::c_int;
    }
    // SAFETY: setiopolicy_np takes no pointers.
    unsafe { setiopolicy_np(IOPOL_TYPE_DISK, IOPOL_SCOPE_PROCESS, IOPOL_THROTTLE) };
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn lower_io() {}

#[cfg(test)]
mod tests;
