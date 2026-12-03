//! The AI tools' skills, which agents' tests never read.
use futures_util::future::BoxFuture;
use shoal_protocol::agent::Agent;

use super::Recorded;
use crate::daemon::Skills;

impl Skills for Recorded {
    fn install_skills<'a>(&'a self, _: &'a Agent) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}
