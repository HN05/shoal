use std::{
    ffi::{OsStr, OsString},
    os::unix::ffi::OsStrExt as _,
    path::Path,
};

use anyhow::{Context as _, Result, ensure};

use crate::{
    agents::trust::{CLAUDE_CODE, CODEX, TrustFile},
    caller::Caller,
    env,
    model::{Repository, Space},
};
use shoal_protocol::transcripts::AgentEnvironment;

#[cfg(test)]
mod tests;

pub struct App {
    pub name: &'static str,
    pub program: &'static str,
    /// Needed when the launcher cannot install the app.
    pub bundle: Option<&'static str>,
    pub trust: Option<&'static TrustFile>,
    /// Checks before a space is picked.
    pub check: fn(&[OsString]) -> Result<()>,
    pub args: fn(&Path, Vec<OsString>) -> Vec<OsString>,
}

impl App {
    pub fn available(&self, search_path: &OsStr) -> bool {
        crate::tools::program_available(self.program, search_path)
            && self.bundle.is_none_or(|bundle| Path::new(bundle).exists())
    }
}

/// Opened with the link `claude --desktop` opens, which needs no Claude account
/// sign-in of the CLI.
pub static CLAUDE: App = App {
    name: "Claude app",
    program: "open",
    bundle: Some("/Applications/Claude.app"),
    trust: Some(&CLAUDE_CODE),
    check: macos_without_arguments,
    args: new_session,
};

/// `codex app` offers to install it when it is missing.
pub static CODEX_APP: App = App {
    name: "codex app",
    program: "codex",
    bundle: None,
    trust: Some(&CODEX),
    check: any_arguments,
    args: app_subcommand,
};

/// The T3 Code app must already be running.
pub static T3: App = App {
    name: "t3 app",
    program: "t3",
    bundle: None,
    trust: None,
    check: any_arguments,
    args: app_subcommand,
};

fn any_arguments(_args: &[OsString]) -> Result<()> {
    Ok(())
}

fn app_subcommand(directory: &Path, args: Vec<OsString>) -> Vec<OsString> {
    [OsString::from("app"), directory.into()]
        .into_iter()
        .chain(args)
        .collect()
}

/// The Claude app opens through `open` on macOS, and its link carries no
/// arguments.
fn macos_without_arguments(args: &[OsString]) -> Result<()> {
    ensure!(
        cfg!(target_os = "macos"),
        "the Claude app opens spaces only on macOS"
    );
    ensure!(args.is_empty(), "the Claude app takes no arguments");
    Ok(())
}

fn new_session(directory: &Path, _args: Vec<OsString>) -> Vec<OsString> {
    let folder = shoal_core::percent::encoded(directory.as_os_str().as_bytes());
    vec![format!("claude://code/new?folder={folder}").into()]
}

/// Untracked. An app with a trust file trusts that directory first, as
/// `repository`'s agents do when the space has one.
pub async fn hand_off(
    caller: Caller<'_>,
    space: &Space,
    repository: Option<&Repository>,
    app: &App,
    args: Vec<OsString>,
) -> Result<i32> {
    let paths = caller.paths;
    let directory = space.workdir.path();
    ensure!(
        directory.is_dir(),
        "the directory of space {} is missing: {}",
        space.label(),
        directory.display()
    );
    let args = (app.args)(directory, args);
    if let Some(trust) = app.trust {
        // The app runs with this process's environment, not the space's.
        let environment = AgentEnvironment::inherited(&paths.home, caller.env);
        // The app opens there without other working directories.
        let launch = (directory, &[][..]);
        super::trust::directory(trust, paths, &environment, repository, launch).await;
    }
    run_launcher(app, directory, args).await
}

pub fn ensure_opens(app: &App, args: &[OsString]) -> Result<()> {
    (app.check)(args)?;
    crate::tools::ensure_program(app.name, app.program)
}

/// The launcher hands the directory to another process; its short-lived command
/// is not the agent session and must not own or kill the app's process group.
async fn run_launcher(app: &App, directory: &Path, args: Vec<OsString>) -> Result<i32> {
    let mut launcher = tokio::process::Command::new(app.program);
    env::hand_down(launcher.as_std_mut());
    let status = launcher
        .args(args)
        .current_dir(directory)
        .env_remove(env::SHELL_DIRECTIVE)
        .status()
        .await
        .with_context(|| format!("launch {}", app.name))?;
    Ok(shoal_core::execution::exit_code(status))
}
