use std::{ffi::OsStr, path::PathBuf};

use anyhow::Result;
use shoal_daemon_base::signals::Wake;

use crate::{
    daemon::{Manager, events::ShoalEventKind, log, notifications::AlertKind},
    sessions::HostName,
    tools::{Dependency, Tool},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CheckStatus {
    Ok,
    Warning,
    Error,
}

pub(super) struct Check {
    pub(super) status: CheckStatus,
    pub(super) message: String,
}

impl Check {
    pub(super) fn new(status: CheckStatus, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

fn dependencies(path: Option<&OsStr>) -> Vec<Check> {
    let git = dependency(
        "git",
        Dependency::Required,
        path.and_then(crate::env::git::find),
    );
    let tools = Tool::dependencies().map(|(tool, needed)| {
        let program = tool.program();
        let found = path.and_then(|path| {
            crate::fsutil::executables::find_executable(OsStr::new(program), path)
        });
        dependency(program, needed, found)
    });
    std::iter::once(git).chain(tools).collect()
}

fn dependency(program: &str, needed: Dependency, executable: Option<PathBuf>) -> Check {
    let (status, message) = match executable {
        Some(path) => (
            CheckStatus::Ok,
            format!("{} on the daemon's PATH", path.display()),
        ),
        None => (
            match needed {
                Dependency::Required => CheckStatus::Error,
                Dependency::Optional(_) => CheckStatus::Warning,
            },
            format!(
                "{program} is missing or not executable on the daemon's PATH{}; install it and restart the daemon with the updated PATH",
                match needed {
                    Dependency::Required => String::new(),
                    Dependency::Optional(reason) => format!(" ({reason})"),
                }
            ),
        ),
    };
    Check::new(status, message)
}

fn default_host(default: HostName, installed: impl FnOnce(HostName) -> Result<()>) -> Check {
    match installed(default) {
        Ok(()) => Check::new(
            CheckStatus::Ok,
            format!("{default}, the default terminal host, is installed"),
        ),
        Err(error) => Check::new(
            CheckStatus::Error,
            format!(
                "The default terminal host is missing: {error:#}; install it and restart the daemon with the updated PATH, or set terminal.default_host to another host"
            ),
        ),
    }
}

pub(super) fn configured_default_host(config: &crate::config::Config) -> Option<HostName> {
    config
        .resolve(&crate::config::repo::ConfigLayers::default())
        .ok()
        .map(|settings| settings.terminal.default_host)
}

async fn checkout(repo: &crate::model::Repository) -> Check {
    match shoal_git::bare_flag_problem(&repo.path).await {
        Ok(None) => Check::new(CheckStatus::Ok, "Git config does not set core.bare"),
        Ok(Some(problem)) => Check::new(
            CheckStatus::Warning,
            format!("{problem}, then check git status: the index may lag behind HEAD"),
        ),
        Err(error) => Check::new(
            CheckStatus::Error,
            format!("Could not check {}: {error:#}", repo.path.display()),
        ),
    }
}

async fn root_dir(root: Result<PathBuf>) -> Check {
    let root = root
        .and_then(|root| shoal_daemon_base::ownership::paths::canonical_with_missing_tail(&root));
    let checked = match root {
        Ok(root) => shoal_daemon_base::writable::ensure_writable(&root)
            .await
            .map(|()| root),
        Err(error) => Err(error),
    };
    match checked {
        Ok(root) => Check::new(
            CheckStatus::Ok,
            format!("The daemon can write to {}", root.display()),
        ),
        Err(error) => Check::new(
            CheckStatus::Error,
            format!("Cannot use root_dir: {error:#}"),
        ),
    }
}

fn global_config_check(paths: &crate::paths::Paths) -> Check {
    let redundant = crate::config::Config::load_with_templates(paths).map(|config| {
        (config.global_layers().iter())
            .flat_map(|layer| layer.config.normalize())
            .collect::<Vec<_>>()
    });
    match redundant {
        Ok(redundant) if redundant.is_empty() => Check::new(
            CheckStatus::Ok,
            "The global config sets no redundant settings".to_owned(),
        ),
        Ok(redundant) => Check::new(CheckStatus::Warning, redundant.join("; ")),
        Err(error) => Check::new(
            CheckStatus::Error,
            format!("Could not read the global config: {error:#}"),
        ),
    }
}

pub async fn watch_environment(manager: std::sync::Arc<Manager>) {
    loop {
        {
            let _operation = manager.gates.operation().await;
            manager
                .slow_record
                .pass("environment", manager.report_environment())
                .await;
        }
        manager.signals.environment_recheck().await;
    }
}

impl Manager {
    /// Rechecks the environment in [`watch_environment`], since the checks can
    /// outlast a reply's budget.
    pub async fn reload_config_and_recheck(&self) -> Result<()> {
        let reloaded = match self.reload_config().await {
            Ok(()) => self.apply_rex_config().await,
            refused => refused,
        };
        let refused = reloaded.as_ref().err();
        (crate::daemon::events::record_shoal_outcome(
            &self.store,
            ShoalEventKind::ConfigReloaded,
            refused,
        ))
        .await;
        reloaded?;
        self.signals.wake(Wake::Environment.into());
        Ok(())
    }

    pub async fn report_environment(&self) {
        let mut checks: Vec<_> = dependencies(Some(shoal_core::env::inherited_path()))
            .into_iter()
            .filter(|check| check.status == CheckStatus::Error)
            .collect();
        if let Some(host) = configured_default_host(&self.config()) {
            let inherited = self.config_state.inherited();
            checks.push(default_host(host, |host| {
                crate::sessions::ensure_installed(host, inherited)
            }));
        }
        checks.push(root_dir(self.config().root_dir(&self.paths)).await);
        checks.push(global_config_check(&self.paths));
        for repo in self.repositories.list() {
            checks.push(checkout(&repo).await);
        }
        let mut problems: Vec<String> = checks
            .into_iter()
            .filter(|check| check.status != CheckStatus::Ok)
            .map(|check| check.message)
            .collect();
        // Only a changed answer matters: a host Shoal cannot reach now keeps
        // the forge it answered before, which a machine offline at boot needs.
        match self.forges.recheck_forge_hosts().await {
            Ok(rechecks) => {
                problems.extend(rechecks.iter().map(|(host, change)| change.message(host)))
            }
            Err(error) => log!("environment check skipped forge hosts: {error:#}"),
        }
        for problem in problems {
            self.coordination
                .notify(self, None, AlertKind::EnvironmentProblem, problem)
                .await;
        }
    }
}

#[cfg(test)]
mod tests;
