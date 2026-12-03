//! The AI tools' skills, whose installs the fixture records.
use std::{collections::BTreeMap, ffi::OsString};

use futures_util::future::BoxFuture;
use shoal_core::{ai::SkillDirectory, config::Effective};
use shoal_protocol::agent::Agent;

use super::{InstalledSkills, Recorded};
use crate::daemon::Skills;

impl Skills for Recorded {
    fn install_skills<'a>(
        &'a self,
        agent: &'a Agent,
        _: &'a Effective,
        environment: &'a BTreeMap<String, OsString>,
    ) -> BoxFuture<'a, Option<SkillDirectory>> {
        let installed = InstalledSkills::Launch(agent.clone(), environment.clone());
        self.installed_skills.lock().unwrap().push(installed);
        Box::pin(async { None })
    }

    fn install_skills_in<'a>(
        &'a self,
        agent: &'a Agent,
        directory: &'a SkillDirectory,
    ) -> BoxFuture<'a, ()> {
        let installed = InstalledSkills::In(agent.clone(), directory.clone());
        self.installed_skills.lock().unwrap().push(installed);
        Box::pin(async {})
    }
}
