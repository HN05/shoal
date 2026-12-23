use crate::paths::StateFiles;
use futures_util::future::LocalBoxFuture;
use shoal_core::python::GenerateCommands;

use crate::cli::{self, Cli};
use crate::{
    WORKER_STACK, build, client, daemon_handoff::Handoff, env, installed, paths::Paths, profile,
    releases, stdout,
};

pub type RunDaemon = fn(
    Paths,
    env::Environment,
    bool,
    Option<Handoff>,
    GenerateCommands,
) -> LocalBoxFuture<'static, anyhow::Result<()>>;

#[derive(Clone, Copy)]
pub struct DaemonBuild {
    pub run: RunDaemon,
    pub state_version: i64,
}

pub(crate) struct Daemon {
    pub(crate) build: DaemonBuild,
    pub(crate) handoff: Option<Handoff>,
}

pub fn run(daemon: DaemonBuild) {
    let env = env::Environment::inherited();
    let completing = env.clone();
    clap_complete::CompleteEnv::with_factory(move || cli::completion::command(completing.clone()))
        .var(env::COMPLETE)
        .shells(cli::completion::SHELLS)
        .complete();
    build::keep_user_files_choice(&env);
    cli::output::keep_terminal(&env);
    let mut cli = Cli::from_args(&env);
    // SAFETY: no other threads exist before the runtime starts, so nothing
    // else owns a descriptor yet.
    unsafe { releases::take_inherited(&env) };
    let wraps_execution = (cli.command.as_ref()).is_some_and(cli::Command::wraps_execution);
    let runs_daemon = cli.command.as_ref().is_some_and(cli::Command::runs_daemon);
    // What the daemon and agents start reads Git's system config without
    // asking Git again.
    env::git::keep_environment(&env, wraps_execution || runs_daemon);
    if wraps_execution {
        let releases = Paths::new(&env, cli.state_dir.clone())
            .ok()
            .map(|paths| releases::Releases::new(paths.releases()));
        // SAFETY: no other threads exist before the runtime starts.
        unsafe { releases::responsibility::claim(releases, &env) };
    }
    cli.daemon_handoff = Handoff::take(&env).unwrap_or_else(|error| {
        eprintln!("error: {error:#}");
        std::process::exit(1);
    });
    if cli.daemon_handoff.is_some()
        && !matches!(
            cli.command,
            Some(cli::Command::Service(
                cli::args::service::ServiceCommand::Daemon {
                    command: cli::args::service::DaemonCommand::Run(
                        cli::args::service::DaemonRunArgs { managed: true }
                    )
                }
            ))
        )
    {
        eprintln!("error: daemon handoff requires managed daemon run");
        std::process::exit(1);
    }
    // An update may replace the binary while the command runs, which the
    // hand-over after a failure tells by the file it started from.
    installed::remember_started();
    profile::start(&env);
    // A program speaking the public API connects as an app does: a refusal
    // outside its scope reaches it as one, rather than as an approval of
    // the `shoal rpc` command line.
    if !matches!(
        cli.command,
        Some(cli::Command::Integration(
            cli::args::integration::IntegrationCommand::Rpc(_)
        ))
    ) {
        client::connection::supervise(&super::supervision::Command);
    }
    run_cli(cli, env, daemon);
}

/// The worker threads of a command's runtime. A command mostly waits, and a
/// machine keeps dozens of them running, each thread with a stack and
/// allocator pages of its own. Two let a task go on while another computes.
const COMMAND_WORKERS: usize = 2;

fn run_cli(cli: Cli, env: env::Environment, daemon: DaemonBuild) {
    let mut runtime = tokio::runtime::Builder::new_multi_thread();
    if !cli.command.as_ref().is_some_and(cli::Command::runs_daemon) {
        runtime.worker_threads(COMMAND_WORKERS);
    }
    runtime
        .enable_all()
        .thread_stack_size(WORKER_STACK)
        .build()
        .expect("build the Tokio runtime")
        .block_on(run_commands(cli, env, daemon));
}

/// Every command's failure arrives here once the command has unwound, with
/// its terminal restored, so a command an update interrupted continues
/// from the installed release.
async fn run_commands(cli: Cli, env: env::Environment, daemon: DaemonBuild) {
    let json_output = cli.json;
    // Output without a final newline is still buffered, and the flush on exit
    // ignores a closed reader, so flush it here where that reaches the error.
    let result = cli::commands::run(cli, env, daemon)
        .await
        .and_then(|code| stdout::flush().map(|()| code));
    match result {
        Ok(code) => std::process::exit(code),
        Err(error) if error.downcast_ref::<cli::ui::SelectionCanceled>().is_some() => {
            std::process::exit(130)
        }
        Err(error) if error.downcast_ref::<stdout::StdoutClosed>().is_some() => {
            std::process::exit(stdout::CLOSED_STATUS)
        }
        Err(error) => {
            let error = installed::hand_over(error, client::connection::answered_change());
            if json_output {
                let printed = client::output::json(&cli::output::json_error(&error));
                eprintln!("{}", printed.unwrap_or_default());
            } else {
                eprintln!(
                    "{} {error:#}",
                    cli::output::Palette::stderr(false).paint(cli::output::Style::Error, "error:")
                );
            }
            std::process::exit(1);
        }
    }
}
