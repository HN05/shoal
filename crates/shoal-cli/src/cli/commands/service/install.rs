//! `shoal daemon install`.
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};

use super::daemon::stop_daemon;
use crate::client::output::daemon::Installed;
use crate::{
    cli::{client, context::Context, output::Style, shell},
    protocol::{Exit, ExitRequest, ExitWhen},
    service::{self, Platform},
};
use notes::Notes;

mod notes;

pub(super) async fn install(
    ctx: &Context,
    dry_run: bool,
    executable: Option<PathBuf>,
) -> Result<i32> {
    let executable = service::executable(executable)?;
    let platform = Platform::current()?;
    if dry_run {
        return show_definition(ctx, &executable, platform);
    }
    let preserve_running = running_service(ctx, platform).await?;
    let (config, config_created) = crate::config::Config::install(&ctx.paths)?;
    let changed = ctx
        .progress(
            "Installing daemon service",
            service::setup(&ctx.paths, &executable, preserve_running),
        )
        .await?;
    ctx.progress("Waiting for daemon", client::wait(&ctx.paths, true))
        .await?;
    let notes = Notes::find(&ctx.paths, changed && preserve_running).await;
    ctx.emit_styled(
        Style::Success,
        "Daemon service installed and running",
        Installed {
            running: true,
            service_file: service::file(&ctx.paths, platform),
            config: config.clone(),
            config_created,
            shell_init: shell::INIT_COMMAND.to_owned(),
            installed_terminal_hosts: notes.installed_terminal_hosts(),
            restart_needed: notes.restart_needed,
            path: service::search_path(),
            path_agents: (notes.agent_tools.as_ref()).map(|tools| tools.found.clone()),
            linger: notes.linger,
        },
    )?;
    if !ctx.json {
        notes.print(&ctx.paths, &config, config_created);
    }
    Ok(0)
}

/// Print the definition install would write, writing nothing.
fn show_definition(ctx: &Context, executable: &Path, platform: Platform) -> Result<i32> {
    let definition = service::definition(&ctx.paths, executable, platform)?;
    ctx.show(&definition, |definition| {
        outln!("# {}\n{}", definition.path.display(), definition.content);
    })?;
    Ok(0)
}

/// Whether a daemon of the service runs and keeps running through the
/// install. A foreground daemon refuses the install; a daemon of an
/// incompatible release stops first.
async fn running_service(ctx: &Context, platform: Platform) -> Result<bool> {
    match ctx
        .progress("Checking daemon", client::status(&ctx.paths))
        .await
    {
        Ok(Some(status)) => {
            ensure!(
                status.managed,
                "a foreground daemon is running; stop it before setting up the service"
            );
            Ok(true)
        }
        Ok(None) => Ok(false),
        Err(error) if error.is::<shoal_protocol::connection::ProtocolMismatch>() => {
            stop_incompatible(ctx, platform).await?;
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

/// Stop the service's daemon, which speaks another protocol, through the
/// service manager.
async fn stop_incompatible(ctx: &Context, platform: Platform) -> Result<()> {
    // Stop checks the installed state directory and waits for the socket to
    // become unreachable before install can replace the definition.
    ensure!(
        service::file(&ctx.paths, platform).is_file(),
        "daemon protocol mismatch and no installed service; stop the foreground daemon, then rerun `shoal daemon install`"
    );
    if !ctx.json {
        eprintln!("Updating daemon service after a protocol change...");
    }
    let request = ExitRequest {
        exit: Exit::Restart,
        when: ExitWhen::Now,
    };
    let stopping = stop_daemon(&ctx.paths, request, |_| {});
    ctx.progress("Stopping incompatible daemon", stopping).await.context(
        "could not stop the incompatible daemon service; stop any foreground daemon before rerunning `shoal daemon install`",
    )?;
    Ok(())
}
