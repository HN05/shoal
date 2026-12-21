use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;

use anyhow::Result;
use shoal_core::named_commands::CommandEntries;
use shoal_daemon_base::{attestations::Attestable, callers::Caller, log};
use shoal_forge_types::{
    ForgeRepo,
    activity::status::CheckResult,
    ci::commit_status::{CommitStatus, StatusState},
};
use shoal_git as git;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    config::permissions::Pushes,
    model::Workspace,
    runs::{CommandKey, Configured},
    space_names::SpaceSelector,
};
use shoal_refs::CommitId;

use crate::{Links, daemon::Daemon};

const REMEMBERED_ATTESTATIONS: usize = 1024;

/// The statuses that successful runs attest on recent commits, posted
/// wherever the forge lacks them.
#[derive(Default)]
pub struct AttestedStatuses(Mutex<VecDeque<(AttestedCommit, CommitStatus)>>);

#[derive(Debug, Clone, PartialEq, Eq)]
struct AttestedCommit {
    repository: String,
    commit: CommitId,
}

impl AttestedCommit {
    fn new(forge: &ForgeRepo, commit: &CommitId) -> Self {
        Self {
            repository: forge.repository_url(),
            commit: commit.clone(),
        }
    }
}

impl AttestedStatuses {
    fn of(&self, commit: &AttestedCommit) -> Vec<CommitStatus> {
        (self.lock().iter())
            .filter(|(attested, _)| attested == commit)
            .map(|(_, status)| status.clone())
            .collect()
    }

    fn record(&self, commit: AttestedCommit, status: CommitStatus) {
        let mut recorded = self.lock();
        recorded.retain(|(attested, kept)| *attested != commit || kept.context != status.context);
        recorded.push_back((commit, status));
        if recorded.len() > REMEMBERED_ATTESTATIONS {
            recorded.pop_front();
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<(AttestedCommit, CommitStatus)>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

struct AttestedRun<'a> {
    command: &'a CommandKey,
    configured: Option<&'a Configured>,
}

fn attestation_context(check: &str) -> String {
    format!("shoal/attest/{check}")
}

fn attested_check<'a>(
    checks: &'a BTreeMap<String, String>,
    commands: &CommandEntries,
    run: &AttestedRun<'_>,
    push: Pushes,
) -> Option<&'a str> {
    let (CommandKey::Named(name), Some(configured)) = (run.command, run.configured) else {
        return None;
    };
    let in_full = !configured.forwarded_arguments
        && commands.get(name).map(|entry| &entry.argv) == Some(&configured.definition);
    (in_full && push != Pushes::Deny)
        .then(|| checks.get(name))
        .flatten()
        .map(String::as_str)
}

fn still_attestable(attestable: &Attestable, committed: Option<&CommitId>) -> bool {
    committed == Some(&attestable.commit)
}

fn attestation_status(attestable: &Attestable) -> CommitStatus {
    CommitStatus {
        context: attestation_context(&attestable.check),
        state: StatusState::Success,
        description: format!("shoal run {} passed", attestable.command),
        target_url: None,
    }
}

impl Links {
    pub async fn attestable(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &SpaceId,
        command: &CommandKey,
        configured: Option<&Configured>,
    ) -> Option<Attestable> {
        let run = AttestedRun {
            command,
            configured,
        };
        let read = self.read_attestable(daemon, caller, space, &run);
        read.await.unwrap_or_else(|error| {
            log!("could not read what {command} in {space} attests: {error:#}");
            None
        })
    }

    async fn read_attestable(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &SpaceId,
        run: &AttestedRun<'_>,
    ) -> Result<Option<Attestable>> {
        let Some(workspace) = attesting_workspace(daemon, space).await? else {
            return Ok(None);
        };
        let settings = daemon.settings().workspace_settings(&workspace).await?;
        let permissions = (daemon.permissions())
            .caller_permissions(caller, Some(workspace.repository_id()))
            .await?;
        let (checks, push) = (&settings.ci.attest, permissions.push.value);
        let Some(check) = attested_check(checks, &settings.commands, run, push) else {
            return Ok(None);
        };
        let Some(commit) = git::status::committed_head(&workspace.path).await? else {
            return Ok(None);
        };
        Ok(Some(Attestable {
            workspace: workspace.id.clone(),
            command: run.command.to_string(),
            check: check.to_owned(),
            commit,
        }))
    }

    pub async fn still_attests(&self, daemon: &dyn Daemon, attestable: &Attestable) -> bool {
        let read = async {
            let Some(workspace) = attesting_workspace(daemon, &attestable.workspace).await? else {
                return Ok(None);
            };
            git::status::committed_head(&workspace.path).await
        };
        match read.await {
            Ok(committed) => still_attestable(attestable, committed.as_ref()),
            Err(error) => {
                log!(
                    "could not read whether {} still attests {}: {error:#}",
                    attestable.command,
                    attestable.commit.short()
                );
                false
            }
        }
    }

    pub async fn attest(&self, daemon: &dyn Daemon, attestable: Attestable) {
        if let Err(error) = self.record_attestation(daemon, &attestable).await {
            log!(
                "could not attest {} at {}: {error:#}",
                attestable.check,
                attestable.commit.short()
            );
        }
    }

    async fn record_attestation(&self, daemon: &dyn Daemon, attestable: &Attestable) -> Result<()> {
        let Some(workspace) = attesting_workspace(daemon, &attestable.workspace).await? else {
            return Ok(());
        };
        let forge = self.forges.origin_forge(&workspace.path).await?;
        let status = attestation_status(attestable);
        (self.attested_statuses).record(AttestedCommit::new(&forge, &attestable.commit), status);
        (self.post_attested_statuses(&forge, &attestable.commit, &[])).await;
        Ok(())
    }

    pub(super) async fn post_attested_statuses(
        &self,
        forge: &ForgeRepo,
        head: &CommitId,
        checks: &[CheckResult],
    ) {
        let attested = self.attested_statuses.of(&AttestedCommit::new(forge, head));
        for status in attested {
            let context = status.context.clone();
            let posted = self.post_status_where_lacking(forge, head, Some(status), checks);
            if let Err(error) = posted.await {
                log!("could not post {context} on {}: {error:#}", head.short());
            }
        }
    }
}

async fn attesting_workspace(daemon: &dyn Daemon, id: &SpaceId) -> Result<Option<Workspace>> {
    let space = daemon.spaces().space(&SpaceSelector::id(id)).await?;
    Ok(space.into_workspace().ok())
}

#[cfg(test)]
mod tests;
