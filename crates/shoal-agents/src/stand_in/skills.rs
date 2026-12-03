//! The AI tools' skills, which agents' tests never read.
use std::{collections::BTreeMap, ffi::OsString};

use futures_util::future::BoxFuture;
use shoal_core::config::Effective;
use shoal_protocol::agent::Agent;

use super::Recorded;
use crate::daemon::Skills;

impl Skills for Recorded {
    fn install_skills<'a>(
        &'a self,
        _: &'a Agent,
        _: &'a Effective,
        _: &'a BTreeMap<String, OsString>,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}
