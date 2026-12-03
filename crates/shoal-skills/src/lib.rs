//! The skills Shoal's daemon keeps installed in the skill directories of the
//! AI tools on this machine, as `docs/design/modes.md` describes.
use std::{collections::BTreeMap, ffi::OsString, path::PathBuf, sync::Arc};

use anyhow::Result;
use shoal_core::{
    ai::SkillDirectory,
    config::{Effective, repo::ConfigLayers},
};
use shoal_daemon_base::{
    alerts::{About, AlertKind, NewAlert},
    config_state::ConfigState,
    log,
    notifications::Notifications,
};
use shoal_protocol::agent::Agent;

use reach::Reach;
use shoal_core::skills::BUILT_IN;
use skill::Skill;

mod decide;
mod directory;
mod pass;
mod reach;
mod record;
mod skill;

pub struct Skills {
    config: Arc<ConfigState>,
    notifications: Arc<Notifications>,
    home: PathBuf,
    /// Where the daemon's own environment puts the AI tools' config, which
    /// a launch inherits unless its space or tool sets it.
    environment: BTreeMap<String, OsString>,
    /// Where this build may write skills.
    reach: Reach,
    /// Keeps two passes from writing one directory at once.
    passes: tokio::sync::Mutex<()>,
}

impl Skills {
    pub fn new(
        config: Arc<ConfigState>,
        notifications: Arc<Notifications>,
        home: PathBuf,
        environment: BTreeMap<String, OsString>,
    ) -> Self {
        Self {
            reach: Reach::of(&home),
            config,
            notifications,
            home,
            environment,
            passes: tokio::sync::Mutex::new(()),
        }
    }

    /// Install the built-in skills for every AI tool that receives them
    /// under the global config.
    pub async fn install_everywhere(&self) {
        if !self.reach.writes() {
            return;
        }
        match self.directories() {
            Ok(directories) => self.install(directories).await,
            Err(error) => log!("skills: {error:#}"),
        }
    }

    /// Install the built-in skills for `agent`'s AI tool before it launches
    /// under `settings`, its space's, with `environment` over the daemon's,
    /// so it never starts on an old copy; the skill directory the tool
    /// reads there, if it receives skills.
    pub async fn install_for(
        &self,
        agent: &Agent,
        settings: &Effective,
        environment: &BTreeMap<String, OsString>,
    ) -> Option<SkillDirectory> {
        let mut launch = self.environment.clone();
        launch.extend(
            environment
                .iter()
                .map(|(name, value)| (name.clone(), value.clone())),
        );
        let directory = shoal_core::skills::launch_directory(settings, agent, &launch, &self.home)
            .unwrap_or_else(|error| {
                log!("skills for {agent}: {error:#}");
                None
            })?;
        self.install_in(agent, directory.clone()).await;
        Some(directory)
    }

    /// Install the built-in skills in `directory`, where `agent`'s AI tool
    /// read them when it launched, before it starts again there.
    pub async fn install_in(&self, agent: &Agent, directory: SkillDirectory) {
        if self.reach.writes() {
            let tool = agent.name().to_owned();
            self.install(BTreeMap::from([(tool, directory)])).await;
        }
    }

    /// Install the built-in skills in `directories`, and tell the user of
    /// each built-in skill a local one came to take the place of.
    async fn install(&self, directories: BTreeMap<String, SkillDirectory>) {
        let _pass = self.passes.lock().await;
        let reach = self.reach.clone();
        let wanted: Vec<Skill> = BUILT_IN.iter().map(Skill::built_in).collect();
        let shadowed =
            tokio::task::spawn_blocking(move || pass::install(directories, &wanted, &reach));
        let shadowed = match shadowed.await {
            Ok(shadowed) => shadowed,
            Err(error) => return log!("skills: {error}"),
        };
        for shadowed in shadowed {
            self.notifications
                .notify_user(shadowed_alert(&shadowed))
                .await;
        }
    }

    /// The skill directory of each AI tool that receives skills under the
    /// current global config.
    fn directories(&self) -> Result<BTreeMap<String, SkillDirectory>> {
        let settings = self.config.current().resolve(&ConfigLayers::default())?;
        shoal_core::skills::directories(&settings, &self.environment, &self.home)
    }
}

fn shadowed_alert(shadowed: &pass::Shadowed) -> NewAlert {
    let pass::Shadowed { skill, directory } = shadowed;
    let message = format!(
        "A local skill named {skill} in {} takes the place of Shoal's {skill} skill there; remove or rename it to receive Shoal's",
        directory.display()
    );
    NewAlert::shoal(AlertKind::EnvironmentProblem, About::default(), message)
}

/// Install the built-in skills at startup, which an upgrade causes, and
/// again after each config reload.
pub async fn run(skills: Arc<Skills>) {
    let mut reloads = skills.config.watch();
    loop {
        skills.install_everywhere().await;
        if reloads.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests;
