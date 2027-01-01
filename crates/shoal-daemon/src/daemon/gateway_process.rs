use std::{collections::BTreeSet, process::Stdio, sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use backon::ExponentialBuilder;
use shoal_protocol::{
    alerts::AlertKind,
    gateway::{Provider, Settings, Startup},
    protocol,
};
use shoal_retry::Delays;
use tokio::{
    io::{AsyncBufReadExt as _, BufReader},
    process::{Child, ChildStderr, ChildStdin, Command},
    sync::watch,
    time::Instant,
};

use super::{Manager, log};

const SETTLED_AFTER: Duration = Duration::from_secs(60);

fn restart_delays() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(Duration::from_secs(60))
}

struct Restarts {
    delays: Delays,
}

impl Default for Restarts {
    fn default() -> Self {
        Self {
            delays: Delays::new(restart_delays()),
        }
    }
}

impl Restarts {
    fn after(&mut self, ran: Duration) -> Duration {
        if ran >= SETTLED_AFTER {
            self.delays.reset();
            return Duration::ZERO;
        }
        self.delays.take()
    }
}

enum Ran {
    Exited(Duration),
    Changed,
}

/// The gateway exits once its standard input closes.
struct Running {
    child: Child,
    _input: ChildStdin,
}

pub(super) async fn run(manager: Arc<Manager>) {
    let mut reloads = manager.config_state.watch();
    let mut restarts = Restarts::default();
    loop {
        reloads.borrow_and_update();
        let Some(settings) = wanted(&manager).await else {
            let _ = reloads.changed().await;
            continue;
        };
        match run_until_changed(&manager, &settings, &mut reloads).await {
            Ran::Changed => restarts.delays.reset(),
            Ran::Exited(ran) => {
                let delay = restarts.after(ran);
                tokio::select! {
                    () = tokio::time::sleep(delay) => {}
                    _ = reloads.changed() => {}
                }
            }
        }
    }
}

async fn run_until_changed(
    manager: &Manager,
    settings: &Settings,
    reloads: &mut watch::Receiver<Arc<crate::config::Config>>,
) -> Ran {
    let started = Instant::now();
    let mut running = match start(manager, settings.clone()).await {
        Ok(running) => running,
        Err(error) => {
            log!("gateway: not started: {error:#}");
            return Ran::Exited(started.elapsed());
        }
    };
    loop {
        tokio::select! {
            exited = running.child.wait() => {
                match exited {
                    Ok(status) => log!("gateway: exited with {status}"),
                    Err(error) => log!("gateway: its exit was not read: {error}"),
                }
                return Ran::Exited(started.elapsed());
            }
            changed = reloads.changed() => {
                if changed.is_err() {
                    std::future::pending::<()>().await;
                }
                if wanted(manager).await.as_ref() != Some(settings) {
                    let _ = running.child.kill().await;
                    log!("gateway: stopped for its new settings");
                    return Ran::Changed;
                }
            }
        }
    }
}

async fn start(manager: &Manager, settings: Settings) -> Result<Running> {
    let mut child = (gateway_command(manager)?.spawn()).context("start the gateway")?;
    let (Some(mut input), Some(errors)) = (child.stdin.take(), child.stderr.take()) else {
        anyhow::bail!("the gateway has no standard input or error");
    };
    tokio::spawn(log_lines(errors));
    let startup = Startup {
        credential: manager.gateway.clone(),
        settings,
    };
    protocol::write(&mut input, &startup).await?;
    log!("gateway: started on {}", startup.settings.listen);
    Ok(Running {
        child,
        _input: input,
    })
}

fn gateway_command(manager: &Manager) -> Result<Command> {
    let worker = shoal_core::workers::Worker::Gateway;
    let argv = shoal_core::workers::internal_command(&manager.paths, false, worker)?;
    let mut command = shoal_core::workers::detached_command(&argv);
    command
        .current_dir(&manager.paths.home)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    Ok(command)
}

async fn log_lines(errors: ChildStderr) {
    let mut lines = BufReader::new(errors).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        log!("{line}");
    }
}

async fn wanted(manager: &Manager) -> Option<Settings> {
    match settings(manager).await {
        Ok(settings) => settings,
        Err(error) => {
            let message = format!(
                "Shoal runs no gateway: {error:#}; fix [machine.gateway] and run shoal config reload"
            );
            log!("gateway: {message}");
            (manager.coordination)
                .notify(manager, None, AlertKind::EnvironmentProblem, message)
                .await;
            None
        }
    }
}

async fn settings(manager: &Manager) -> Result<Option<Settings>> {
    let config = manager.config();
    let gateway = &config.machine.gateway;
    if !gateway.enabled || !manager.acts_on_global_config() {
        return Ok(None);
    }
    let forges = match gateway.provider.issuer {
        Some(_) => BTreeSet::new(),
        None => forge_origins(manager).await,
    };
    let issuer = gateway.issuer(&forges)?;
    let setting = "machine.gateway.provider.client_secret";
    let secret = (gateway.provider.client_secret.as_ref())
        .with_context(|| format!("{setting} is not set"))?;
    let secret = manager
        .config_state
        .values()
        .resolve(setting, secret)
        .await?;
    let client_id = (gateway.provider.client_id.clone())
        .context("machine.gateway.provider.client_id is not set")?;
    Ok(Some(Settings {
        listen: gateway.listen,
        url: gateway.advertised(),
        accounts: gateway.accounts.clone(),
        provider: Provider {
            issuer,
            client_id,
            client_secret: secret.into(),
        },
    }))
}

async fn forge_origins(manager: &Manager) -> BTreeSet<String> {
    let mut origins = BTreeSet::new();
    for repository in manager.repositories.list() {
        if repository.contribution {
            continue;
        }
        match manager.forges.checkout_forge(&repository).await {
            Ok(forge) => {
                origins.insert(format!("{}://{}", forge.web_scheme(), forge.host));
            }
            Err(error) => log!(
                "gateway: the forge of {} not read: {error:#}",
                repository.display_name()
            ),
        }
    }
    origins
}

#[cfg(test)]
mod tests;
