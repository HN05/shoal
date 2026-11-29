//! What `shoal daemon install` points out once the service runs: what the
//! machine still lacks, and what the user still has to do.
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

use super::super::super::skill;
use crate::{
    agents,
    cli::shell,
    config::{Effective, repo::ConfigLayers},
    paths::Paths,
    service,
    sessions::HostName,
    terminal,
};

pub(super) struct Notes {
    /// Whether the install changed the definition of a daemon that kept
    /// running.
    pub(super) restart_needed: bool,
    hosts: TerminalHosts,
    /// None while the global config does not load.
    pub(super) agent_tools: Option<AgentTools>,
    /// Whether systemd keeps the daemon running after the user's last
    /// session ends, none where it cannot tell.
    pub(super) linger: Option<bool>,
}

impl Notes {
    pub(super) async fn find(paths: &Paths, restart_needed: bool) -> Self {
        let settings = crate::config::Config::load(paths)
            .and_then(|config| config.resolve(&ConfigLayers::default()))
            .ok();
        Self {
            restart_needed,
            hosts: TerminalHosts::find(settings.as_ref()),
            agent_tools: (settings.as_ref())
                .map(|settings| AgentTools::find(settings, service::search_path())),
            linger: service::lingers().await,
        }
    }

    pub(super) fn installed_terminal_hosts(&self) -> Vec<HostName> {
        self.hosts.installed.clone()
    }

    /// Print each note that applies, after the install wrote the global
    /// `config` when `config_created`.
    pub(super) fn print(&self, paths: &Paths, config: &Path, config_created: bool) {
        if config_created {
            outln!("Wrote the defaults to {}", config.display());
        }
        if self.restart_needed {
            outln!(
                "\nThe running daemon keeps its old settings until `shoal daemon restart`, which keeps its agents running."
            );
        }
        if let Some(note) = self.hosts.missing_default(config) {
            outln!("\n{note}");
        }
        if let Some(note) = self.agent_tools.as_ref().and_then(AgentTools::missing) {
            outln!("\n{note}");
        }
        if self.linger == Some(false) {
            outln!(
                "\nLinger is off for this user, so systemd stops the daemon and its agents when the user's last session ends. `loginctl enable-linger` keeps them running."
            );
        }
        let zsh_directory = std::env::var_os("ZDOTDIR").map(PathBuf::from);
        if !shell::init_configured(&paths.home, zsh_directory.as_deref()) {
            outln!(
                "\nAdd this line to ~/.zshrc or ~/.bashrc for directory navigation and tab completion:\n\n{}",
                shell::INIT_COMMAND
            );
        }
        // Suggest the skill only when the lookup finds none.
        if !skill::installed_anywhere().unwrap_or(true) {
            outln!("\nInstall the agent skill with `shoal skill install`.");
        }
    }
}

pub(super) struct TerminalHosts {
    pub(super) installed: Vec<HostName>,
    /// The global `terminal.default_host`, unknown while the config does not
    /// load.
    pub(super) default: Option<HostName>,
}

impl TerminalHosts {
    fn find(settings: Option<&Effective>) -> Self {
        Self {
            installed: terminal::installed_hosts(),
            default: settings.map(|settings| settings.terminal.default_host),
        }
    }

    /// What to install, or which default host to set in `config`, when the
    /// default host is not installed.
    pub(super) fn missing_default(&self, config: &Path) -> Option<String> {
        let default = self.default.filter(|host| !self.installed.contains(host))?;
        Some(match self.installed.first() {
            Some(installed) => format!(
                "{default}, the default terminal host, is not installed. Install it, or set terminal.default_host = \"{installed}\" in {}.",
                config.display()
            ),
            None => format!(
                "No terminal host is installed, so agents cannot start from a terminal. Install {default}, the default host, or install another host and set terminal.default_host in {}.",
                config.display()
            ),
        })
    }
}

/// The agents the global config defines whose tools the `PATH` the service
/// gives the daemon finds.
pub(super) struct AgentTools {
    pub(super) path: String,
    pub(super) found: Vec<String>,
}

impl AgentTools {
    fn find(settings: &Effective, path: String) -> Self {
        let installed = agents::installed_agents(settings, OsStr::new(&path));
        Self {
            found: (installed.iter())
                .map(|agent| agent.name().to_owned())
                .collect(),
            path,
        }
    }

    /// That the daemon cannot launch an agent, when `PATH` finds none of
    /// their tools.
    pub(super) fn missing(&self) -> Option<String> {
        self.found.is_empty().then(|| {
            format!(
                "The daemon finds no agent tool on the PATH the service gives it, so it cannot launch agents: {}\nRerun `shoal daemon install` from a shell whose PATH finds them.",
                self.path
            )
        })
    }
}

#[cfg(test)]
mod tests;
