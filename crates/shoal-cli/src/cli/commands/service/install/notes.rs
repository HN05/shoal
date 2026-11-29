//! What `shoal daemon install` points out once the service runs: what the
//! machine still lacks, and what the user still has to do.
use std::path::{Path, PathBuf};

use super::super::super::skill;
use crate::{cli::shell, config::repo::ConfigLayers, paths::Paths, sessions::HostName, terminal};

pub(super) struct Notes {
    /// Whether the install changed the definition of a daemon that kept
    /// running.
    pub(super) restart_needed: bool,
    hosts: TerminalHosts,
}

impl Notes {
    pub(super) fn find(paths: &Paths, restart_needed: bool) -> Self {
        Self {
            restart_needed,
            hosts: TerminalHosts::find(paths),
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
    fn find(paths: &Paths) -> Self {
        let default = crate::config::Config::load(paths)
            .and_then(|config| config.resolve(&ConfigLayers::default()))
            .ok()
            .map(|settings| settings.terminal.default_host);
        Self {
            installed: terminal::installed_hosts(),
            default,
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

#[cfg(test)]
mod tests;
