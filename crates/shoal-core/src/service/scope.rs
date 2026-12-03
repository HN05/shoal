//! Starting a program in a transient scope of its own, which the user's
//! systemd service manager places in a slice, apart from the control group
//! of the process starting it. The program keeps that process as its
//! parent, its terminal and its environment: `systemd-run --scope` moves
//! itself into the scope and then runs the program in its place.
use std::{
    ffi::{OsStr, OsString},
    path::PathBuf,
};

use tokio::process::Command;

use super::control::{COMMAND_TIMEOUT, query};
use crate::{env::Environment, fsutil::executables::find_executable, tools::Tool};

/// The first systemd whose `systemd-run` takes `--expand-environment`, which
/// otherwise expands `$` in a scope's arguments.
const UNEXPANDED_ARGUMENTS: u32 = 254;

/// The variables `systemd-run --user` finds the user's service manager by.
const BUS_VARIABLES: [&str; 2] = ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"];

/// The command that starts a program in a scope of its own in `slice`, or
/// in the service manager's default slice without one, at `weight`'s CPU
/// and I/O weight, or the default without one. The scope goes once its
/// processes have and outlives the OOM killer's kill of one of them. `None`
/// where `systemd-run` would change the program's arguments, or where it
/// cannot start a scope from this process, which inherited `env`, as
/// without a user bus.
pub(crate) async fn launcher(
    (slice, weight): (Option<&str>, Option<u32>),
    env: &Environment,
) -> Option<Vec<OsString>> {
    match query(Tool::SystemdRun, &["--version"]).await {
        Ok(version) if keeps_arguments(&version) => {}
        _ => return None,
    }
    let launcher = scope_command(connected_systemd_run(env)?, slice, weight);
    starts_scopes(&launcher).await.then_some(launcher)
}

/// The command that runs `systemd-run` connected to the user's service
/// manager as this process is, whatever environment it is started in, such
/// as a caller's without the user bus: `env` setting the bus variables this
/// process has in `inherited`, which the started program inherits, then
/// `systemd-run`, each by its path on this process's `PATH`; `None` where
/// either is missing.
fn connected_systemd_run(inherited: &Environment) -> Option<Vec<OsString>> {
    let variable = |name: &str| inherited.var_os(name).map(ToOwned::to_owned);
    systemd_run_with_bus(crate::env::inherited_path(), variable)
}

/// [`connected_systemd_run`] for the search path `path` and the variables
/// `variable` reads.
fn systemd_run_with_bus(
    path: &OsStr,
    variable: impl Fn(&str) -> Option<OsString>,
) -> Option<Vec<OsString>> {
    let find =
        |program: &str| find_executable(OsStr::new(program), path).map(PathBuf::into_os_string);
    let mut command = vec![find("env")?];
    command.extend(BUS_VARIABLES.iter().filter_map(|name| {
        let mut assignment = OsString::from(format!("{name}="));
        assignment.push(variable(name)?);
        Some(assignment)
    }));
    command.push(find(Tool::SystemdRun.program())?);
    Some(command)
}

/// What follows `launcher`'s `--` so the program it starts gets the values
/// its own environment gives the bus variables, which the launcher sets to
/// this process's: `env` removing or setting each one `own` says the
/// program's environment removes, `Some(None)`, or sets; none where it
/// changes none.
pub(crate) fn restore_bus(
    launcher: &[OsString],
    own: impl Fn(&str) -> Option<Option<OsString>>,
) -> Vec<OsString> {
    let (Some(env), changed) = (
        launcher.first(),
        BUS_VARIABLES.map(|name| (name, own(name))),
    ) else {
        return Vec::new();
    };
    if changed.iter().all(|(_, value)| value.is_none()) {
        return Vec::new();
    }
    let mut restore = vec![env.clone()];
    // `env` takes its removals before its assignments.
    for (name, value) in &changed {
        if let Some(None) = value {
            restore.extend(["-u".into(), OsString::from(name)]);
        }
    }
    for (name, value) in changed {
        if let Some(Some(value)) = value {
            let mut assignment = OsString::from(format!("{name}="));
            assignment.push(value);
            restore.push(assignment);
        }
    }
    restore
}

/// Whether `launcher` starts a program in an empty environment, which `true`
/// tries once.
async fn starts_scopes(launcher: &[OsString]) -> bool {
    let mut command = Command::new(&launcher[0]);
    command.args(&launcher[1..]).arg("true").env_clear();
    crate::subprocess::Run::new(command)
        .timeout(COMMAND_TIMEOUT)
        .capture()
        .await
        .is_ok_and(|output| output.status.success())
}

/// The command that starts a program in a scope of its own in `slice`, at
/// `weight`, through `systemd_run`, the command that runs `systemd-run`.
fn scope_command(
    systemd_run: Vec<OsString>,
    slice: Option<&str>,
    weight: Option<u32>,
) -> Vec<OsString> {
    let mut launcher = systemd_run;
    launcher.extend(
        [
            "--user",
            "--scope",
            "--quiet",
            "--collect",
            "--expand-environment=no",
            "--property=OOMPolicy=continue",
        ]
        .map(OsString::from),
    );
    if let Some(slice) = slice {
        launcher.push(format!("--slice={slice}").into());
    }
    if let Some(weight) = weight {
        launcher.push(format!("--property=CPUWeight={weight}").into());
        launcher.push(format!("--property=IOWeight={weight}").into());
    }
    launcher.push("--".into());
    launcher
}

/// Whether the systemd that `systemd-run --version` printed `version` for
/// passes a scope's arguments on unchanged.
fn keeps_arguments(version: &str) -> bool {
    version
        .split_whitespace()
        .nth(1)
        .and_then(|number| number.parse::<u32>().ok())
        .is_some_and(|number| number >= UNEXPANDED_ARGUMENTS)
}

#[cfg(test)]
mod tests;
