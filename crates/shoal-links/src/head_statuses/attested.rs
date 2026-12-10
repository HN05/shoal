//! The CI checks that runs of configured commands attest, which Shoal posts
//! as `shoal/attest/<check>` once the forge has the commit.
use std::collections::BTreeMap;

use anyhow::Result;
use shoal_daemon_base::{attestations::Attestable, log};
use shoal_forge_types::{
    ForgeRepo,
    ci::{
        check_state::CheckState,
        commit_status::{CommitStatus, StatusState},
    },
};
use shoal_git as git;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{model::Workspace, runs::CommandKey, space_names::SpaceSelector};
use shoal_refs::CommitId;

use super::PostedOn;
use crate::{Links, daemon::Daemon};

/// The context of the status that attests `check`.
fn attestation_context(check: &str) -> String {
    format!("shoal/attest/{check}")
}

/// The check that `checks`, `[ci.attest]`, names for a run of `command`:
/// only a configured command run in full, without arguments after it,
/// attests one.
fn attested_check<'a>(
    checks: &'a BTreeMap<String, String>,
    command: &CommandKey,
    forwarded_arguments: bool,
) -> Option<&'a str> {
    let CommandKey::Named(name) = command else {
        return None;
    };
    (!forwarded_arguments)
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
    /// What a run of `command` in the space `space` attests once it
    /// succeeds, read as it starts. A failed read is logged and attests
    /// nothing.
    pub async fn attestable(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        command: &CommandKey,
        forwarded_arguments: bool,
    ) -> Option<Attestable> {
        let read = self.read_attestable(daemon, space, command, forwarded_arguments);
        read.await.unwrap_or_else(|error| {
            log!("could not read what {command} in {space} attests: {error:#}");
            None
        })
    }

    async fn read_attestable(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        command: &CommandKey,
        forwarded_arguments: bool,
    ) -> Result<Option<Attestable>> {
        let Some(workspace) = attesting_workspace(daemon, space).await? else {
            return Ok(None);
        };
        let settings = daemon.settings().workspace_settings(&workspace).await?;
        let Some(check) = attested_check(&settings.ci.attest, command, forwarded_arguments) else {
            return Ok(None);
        };
        let Some(commit) = git::status::committed_head(&workspace.path).await? else {
            return Ok(None);
        };
        Ok(Some(Attestable {
            workspace: workspace.id.clone(),
            command: command.to_string(),
            check: check.to_owned(),
            commit,
        }))
    }

    /// Attest the check of `attestable`, whose run succeeded, when its
    /// workspace is still at the commit the run began at, and post it if
    /// the forge has the commit; else a later push or poll posts it. A
    /// failure is logged.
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
        let committed = git::status::committed_head(&workspace.path).await?;
        if !still_attestable(attestable, committed.as_ref()) {
            return Ok(());
        }
        let forge = self.forges.origin_forge(&workspace.path).await?;
        let status = attestation_status(attestable);
        (self.attested_statuses).record(PostedOn::new(&forge, &attestable.commit), status);
        if let Err(error) = (self.post_attested_statuses(&forge, &attestable.commit, &[])).await {
            log!(
                "{} at {} waits for a push to post its attestation: {error:#}",
                attestable.check,
                attestable.commit.short()
            );
        }
        Ok(())
    }

    /// Post the checks attested on `head` of `forge` that the forge, whose
    /// `checks` there are known, lacks.
    pub(super) async fn post_attested_statuses(
        &self,
        forge: &ForgeRepo,
        head: &CommitId,
        checks: &[(String, CheckState)],
    ) -> Result<()> {
        let attested = self.attested_statuses.all_of(&PostedOn::new(forge, head));
        for status in attested {
            (self.post_status_where_lacking(forge, head, Some(status), checks)).await?;
        }
        Ok(())
    }
}

/// The workspace of the space `id`, which a chat lacks.
async fn attesting_workspace(daemon: &dyn Daemon, id: &SpaceId) -> Result<Option<Workspace>> {
    let space = daemon.spaces().space(&SpaceSelector::id(id)).await?;
    Ok(space.into_workspace().ok())
}

#[cfg(test)]
mod tests;
