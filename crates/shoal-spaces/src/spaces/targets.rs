//! Checking the space a request targets before its handler runs: the facts
//! its [`TargetCheck`] judges.
use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};

use crate::{
    Spaces,
    daemon::Daemon,
    model::Space,
    protocol::Target,
    scope::Caller,
    target_checks::{Facts, TargetCheck},
};

impl Spaces {
    /// A space this machine has no record of is left to the handler, which
    /// refuses or forwards it.
    pub async fn check_target(
        &self,
        daemon: &dyn Daemon,
        check: Option<TargetCheck>,
        target: Option<Target<'_>>,
        caller: Option<&Caller>,
    ) -> Result<()> {
        let Some(check) = check else {
            return Ok(());
        };
        if !check.refuses_before_handler() {
            return Ok(());
        }
        // A space's process acts in its own space whatever an acting
        // target names.
        let selector = match target {
            Some(
                Target::Space(selector) | Target::Files(selector) | Target::Removable(selector),
            ) => selector,
            Some(Target::Item(_) | Target::Acting(_)) | None => return Ok(()),
        };
        let Ok(space) = self.space(selector).await else {
            return Ok(());
        };
        let facts = self
            .facts(daemon, caller, check, std::slice::from_ref(&space))
            .await;
        check.judge(&space, &facts).require()
    }

    pub async fn facts(
        &self,
        daemon: &dyn Daemon,
        caller: Option<&Caller>,
        check: TargetCheck,
        spaces: &[Space],
    ) -> Facts {
        let own = caller.and_then(Caller::execution_id);
        Facts {
            busy: match check {
                TargetCheck::SetupWorkspace => self.busy_spaces(own).await,
                _ => HashSet::new(),
            },
            sessions: match check {
                TargetCheck::SessionSpace => self.session_spaces(daemon, spaces).await,
                _ => HashSet::new(),
            },
            directories: match check {
                TargetCheck::DirectorySpace => self.directory_spaces(spaces).await,
                _ => HashSet::new(),
            },
        }
    }

    /// Empty where the store cannot say, which leaves setup to refuse.
    async fn busy_spaces(&self, own: Option<&ExecutionId>) -> HashSet<SpaceId> {
        let (own, records) = (own.cloned(), self.records.clone());
        let busy = self.store.read(move |db| {
            records
                .executions()
                .other_executions(db, None, own.as_ref())
        });
        let busy = busy.await.unwrap_or_default().into_iter();
        busy.map(|(space, _)| space).collect()
    }
}
