//! The CI checks that runs of configured commands attest, which Shoal posts
//! as `shoal/attest/<check>` once the forge has the commit.
use std::collections::BTreeMap;

use anyhow::Result;
use shoal_core::named_commands::CommandEntries;
use shoal_daemon_base::{attestations::Attestable, callers::Caller, log};
use shoal_forge_types::{
    ForgeRepo,
    ci::{
        check_state::CheckState,
        commit_status::{CommitStatus, StatusState},
    },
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

use super::PostedOn;
use crate::{Links, daemon::Daemon};

/// A run of a command, as its wrapper asked to run it.
struct AttestedRun<'a> {
    command: &'a CommandKey,
    configured: Option<&'a Configured>,
}

/// The context of the status that attests `check`.
fn attestation_context(check: &str) -> String {
    format!("shoal/attest/{check}")
}

/// The check that `checks`, `[ci.attest]`, names for `run` by a caller
/// whose `push` permission is `push`, where `commands` define the
/// configured commands. Only a configured command run in full, as
/// `commands` define it, without arguments after it, attests one, and only
/// for a caller that may put commits on the forge.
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

/// Whether a run that began as `attestable` attests its check once it
/// succeeded with the workspace at `committed`, HEAD without uncommitted
/// changes, if any: only at the commit it began at.
fn still_attestable(attestable: &Attestable, committed: Option<&CommitId>) -> bool {
    committed == Some(&attestable.commit)
}

/// The success status that `attestable`'s run posts.
fn attestation_status(attestable: &Attestable) -> CommitStatus {
    CommitStatus {
        context: attestation_context(&attestable.check),
        state: StatusState::Success,
        description: format!("shoal run {} passed", attestable.command),
        target_url: None,
    }
}

impl Links {
    /// What a run of `command` that `caller` asked for in the space `space`
    /// attests once it succeeds, read as it starts. A failed read is logged
    /// and attests nothing.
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

    /// Whether the run of `attestable`, which just ended, still attests:
    /// its workspace is at the commit the run began at, with nothing
    /// uncommitted. A failed read is logged and attests nothing.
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

    /// Attest the check of `attestable`, whose run succeeded and still
    /// attests, and post it if the forge has the commit; else a later push
    /// or poll posts it. A failure is logged.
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
        (self.attested_statuses).record(PostedOn::new(&forge, &attestable.commit), status);
        (self.post_attested_statuses(&forge, &attestable.commit, &[])).await;
        Ok(())
    }

    /// Post the checks attested on `head` of `forge` that the forge, whose
    /// `checks` there are known, lacks. A failure, as on a commit the
    /// forge has yet to receive, is logged, and a later push or poll posts
    /// the status.
    pub(super) async fn post_attested_statuses(
        &self,
        forge: &ForgeRepo,
        head: &CommitId,
        checks: &[(String, CheckState)],
    ) {
        let attested = self.attested_statuses.all_of(&PostedOn::new(forge, head));
        for status in attested {
            let context = status.context.clone();
            let posted = self.post_status_where_lacking(forge, head, Some(status), checks);
            if let Err(error) = posted.await {
                log!("could not post {context} on {}: {error:#}", head.short());
            }
        }
    }
}

/// The workspace of the space `id`, which a chat lacks.
async fn attesting_workspace(daemon: &dyn Daemon, id: &SpaceId) -> Result<Option<Workspace>> {
    let space = daemon.spaces().space(&SpaceSelector::id(id)).await?;
    Ok(space.into_workspace().ok())
}

#[cfg(test)]
mod tests;
