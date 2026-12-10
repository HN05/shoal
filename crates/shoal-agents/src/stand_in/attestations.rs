//! Attestations, which the fixture records: every configured command run
//! in full attests the check `ci` at a fixed commit.
use futures_util::future::BoxFuture;
use shoal_daemon_base::attestations::Attestable;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::runs::CommandKey;

use super::Recorded;
use crate::daemon::Attestations;

impl Attestations for Recorded {
    fn attestable<'a>(
        &'a self,
        space: &'a SpaceId,
        command: &'a CommandKey,
        forwarded_arguments: bool,
    ) -> BoxFuture<'a, Option<Attestable>> {
        let attestable = match command {
            CommandKey::Named(name) if !forwarded_arguments => Some(Attestable {
                workspace: space.clone(),
                command: name.clone(),
                check: "ci".into(),
                commit: "1111111".into(),
            }),
            _ => None,
        };
        Box::pin(async { attestable })
    }

    fn attest(&self, attestable: Attestable) -> BoxFuture<'_, ()> {
        self.attested.lock().unwrap().push(attestable);
        Box::pin(async {})
    }
}
