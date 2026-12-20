pub(super) mod git_credential;
pub(super) use shoal_git::push_gates as push_gate;

use anyhow::{Context, Result};

#[derive(Default)]
pub struct Launch {
    git: Vec<(String, String)>,
}

impl Launch {
    /// Nested commands inherit it.
    pub fn prepare(
        git_profile: Option<&str>,
        git: &crate::config::git_profiles::Git,
    ) -> Result<Self> {
        let git = match git_profile {
            Some(name) => git
                .profile(name)
                .and_then(|profile| profile.settings())
                .with_context(|| format!("agents.git_profile {name}"))?,
            None => Vec::new(),
        };
        Ok(Self { git })
    }

    /// Adds the helper only for the hosts the profile's own credential helper
    /// leaves to it.
    pub fn add_agent_logins<'a>(
        &mut self,
        paths: &crate::paths::Paths,
        hosts: impl IntoIterator<Item = &'a str>,
    ) -> Result<()> {
        let logins = git_credential::settings(paths, hosts, &self.git)?;
        self.git.extend(logins);
        Ok(())
    }

    /// Profile settings follow the `GIT_CONFIG_*` entries the wrapper
    /// inherited, and take precedence over every Git config file.
    pub fn apply(&self, command: &mut std::process::Command, env: &crate::env::Environment) {
        crate::git::config_env::append(command, &self.git, env);
    }
}
