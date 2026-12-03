//! The AI tools' skills, whose installs the fixture records.
use std::{collections::BTreeMap, ffi::OsString};

use futures_util::future::BoxFuture;
use shoal_core::config::Effective;
use shoal_protocol::agent::Agent;

use super::Recorded;
use crate::daemon::Skills;

impl Skills for Recorded {
    fn install_skills<'a>(
        &'a self,
        agent: &'a Agent,
        _: &'a Effective,
        environment: &'a BTreeMap<String, OsString>,
    ) -> BoxFuture<'a, ()> {
        let installed = (agent.clone(), environment.clone());
        self.installed_skills.lock().unwrap().push(installed);
        Box::pin(async {})
    }
}
