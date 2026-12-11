//! Attestations, which the fixture records: every configured command run
//! in full attests the check `ci` at the commit the fixture sets, while
//! that commit stays set.
use futures_util::future::BoxFuture;
use shoal_daemon_base::{attestations::Attestable, callers::Caller};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::runs::{CommandKey, Configured};

use super::Recorded;
use crate::daemon::Attestations;

impl Attestations for Recorded {
    fn attestable<'a>(
        &'a self,
        _: &'a Caller,
        space: &'a SpaceId,
        command: &'a CommandKey,
        configured: Option<&'a Configured>,
    ) -> BoxFuture<'a, Option<Attestable>> {
        let head = self.attested_head.lock().unwrap().clone();
        let attestable = match command {
            CommandKey::Named(name) if configured.is_some_and(|run| !run.forwarded_arguments) => {
                Some(Attestable {
                    workspace: space.clone(),
                    command: name.clone(),
                    check: "ci".into(),
                    commit: head.unwrap_or_else(|| "1111111".into()),
                })
            }
            _ => None,
        };
        Box::pin(async { attestable })
    }

    fn still_attests<'a>(&'a self, attestable: &'a Attestable) -> BoxFuture<'a, bool> {
        let head = self.attested_head.lock().unwrap().clone();
        let still = attestable.commit == head.unwrap_or_else(|| "1111111".into());
        Box::pin(async move { still })
    }

    fn attest(&self, attestable: Attestable) -> BoxFuture<'_, ()> {
        self.attested.lock().unwrap().push(attestable);
        Box::pin(async {})
    }
}
