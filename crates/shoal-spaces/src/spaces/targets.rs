//! Checking the space a request targets before its handler runs: the facts
//! its [`TargetCheck`] judges.
use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    Spaces,
    daemon::Daemon,
    model::Space,
    protocol::Target,
    scope::Caller,
    spaces::selection::{Found, found},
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
        caller: &Caller,
    ) -> Result<()> {
        let selector = match target {
            Some(
                Target::Space(selector)
                | Target::Files(selector)
                | Target::Removable(selector)
                | Target::Acting(selector),
            ) => selector,
            Some(Target::Item(_) | Target::Record(_)) | None => return Ok(()),
        };
        // The handler judges a running job's task space itself.
        if !TargetCheck::takes_task(check) && self.reaches_running_job(selector, check)? {
            return Ok(());
        }
        let Some(check) = check.filter(|check| check.refuses_before_handler()) else {
            return Ok(());
        };
        // A space's process acts in its own space whatever an acting
        // target names, and no task's space has a process.
        if matches!(target, Some(Target::Acting(_))) {
            return Ok(());
        }
        let Ok(space) = self.space(selector).await else {
            return Ok(());
        };
        let facts = self
            .facts(daemon, caller, check, std::slice::from_ref(&space))
            .await;
        facts.judge(check, &space).require()
    }

    /// Whether the space `selector` names is the task space a claimed CI
    /// job runs in, which a request that `check` lets reach a running job
    /// acts on. Refuses any other space a task holds, which a request for a
    /// workspace or a chat cannot act on.
    fn reaches_running_job(
        &self,
        selector: &SpaceSelector,
        check: Option<TargetCheck>,
    ) -> Result<bool> {
        let state = self.store.state();
        let Some(Found {
            id,
            number,
            task: Some(task),
        }) = found(&state, selector)
        else {
            return Ok(false);
        };
        let claimed = self.records.jobs().claimed_spaces(&state).contains(&id);
        match claimed && TargetCheck::reaches_running_job(check) {
            true => Ok(true),
            false => Err(task.refusal(number)),
        }
    }

    pub async fn facts(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        check: TargetCheck,
        spaces: &[Space],
    ) -> Facts {
        let own = caller.execution_id();
        Facts {
            busy: match check {
                TargetCheck::SetupWorkspace => Some(self.busy_spaces(own).await),
                _ => None,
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
        let executions = self.records.executions();
        let busy = executions.other_executions(&self.store.state(), None, own);
        busy.into_iter().map(|(space, _)| space).collect()
    }
}
