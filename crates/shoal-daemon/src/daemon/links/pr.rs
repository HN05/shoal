//! The PR watches spaces opt into, and the merges the user acknowledged.
use anyhow::{Context, Result, ensure};
use shoal_daemon_base::forge_access::ForgeHosts;
use shoal_daemon_base::workspace_heads::current_head;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::CommitId;

use crate::{
    daemon::{Manager, claims::Claim, spaces::removal_notices::Cleanup},
    forge::{ForgeRepo, activity::status::PrStatus, items::reference::ItemRef},
    model::Workspace,
};
use shoal_forge::{RepoRequests, activity::status::StatusRequests, transport::account::Account};
#[cfg(test)]
pub(crate) use shoal_protocol::links::pr::Action;
pub(crate) use shoal_protocol::links::pr::{Registration, RegistrationKind};

/// Prefixes errors from moving stacked workspaces, which a later sweep clears.
const STACK_ERROR: &str = "could not move the workspaces stacked on it";

impl Manager {
    /// Watches survive restarts. A failed lookup never counts as a merge and a
    /// failed removal keeps its registration and ownership records for retry.
    /// Each workspace's item claim, and those of the workspaces stacked on it,
    /// are held only while that workspace is handled. A failure in one
    /// workspace does not skip the others.
    pub async fn sweep_prs(&self) -> Result<()> {
        let mut failed = crate::daemon::cleanup::SpaceFailures::default();
        // The space that holds a base stays until the base's stack moved, so
        // one that can go then goes in this sweep.
        for (holder, base) in self.spaces.bases_held_elsewhere() {
            // The worktree or the space's access may have gone since.
            let Ok(held) = self.spaces.workspace_in(&holder, &base).await else {
                continue;
            };
            match self.advance_held_base(&held).await {
                Ok(None) => {}
                Ok(Some(lookup)) => {
                    failed.push_passing(&held.id, &held.name, &lookup.context(STACK_ERROR));
                }
                Err(error) => failed.push(&held.id, &held.name, &error.context(STACK_ERROR)),
            }
        }
        for listed in self.spaces.list_workspaces().await? {
            if let Err(error) = self.sweep_listed_prs(&listed).await {
                failed.push(&listed.id, &listed.name, &error);
            }
        }
        failed.into_result()
    }

    /// Advances the stack of a worktree whose watched PR a space holds that
    /// works elsewhere. The worktree stays. A failed merge lookup, which the
    /// next sweep repeats, is `Ok(Some(_))`.
    async fn advance_held_base(&self, listed: &Workspace) -> Result<Option<anyhow::Error>> {
        if self.links.pr_registration(&listed.id)?.is_none() || self.pr_sweep_skips(listed).await? {
            return Ok(None);
        }
        let _guard = self.claim_stack(listed).await?;
        let held = (self.spaces)
            .workspace_in(&listed.id, &listed.repository.worktree.id)
            .await?;
        if !ready_for_sweep(&held, listed) {
            return Ok(None);
        }
        let Some(registration) = self.links.pr_registration(&held.id)? else {
            return Ok(None);
        };
        (self.links)
            .advance_held_stack(self, &held, &registration.kind)
            .await
    }

    async fn sweep_listed_prs(&self, listed: &Workspace) -> Result<()> {
        if self.pr_sweep_skips(listed).await? {
            return Ok(());
        }
        // Most workspaces register no PR, and a sweep claims nothing for
        // those: a registration recorded after this read waits for the next
        // sweep. A failed read goes on to report its failure under the claim.
        if matches!(self.links.pr_registration(&listed.id), Ok(None)) {
            return Ok(());
        }
        match self.claim_for_pr_sweep(listed).await? {
            Some((workspace, _guard)) => self.sweep_workspace_prs(&workspace).await,
            None => Ok(()),
        }
    }

    /// Whether the PR sweep skips `listed`, as
    /// [`crate::daemon::file_access::FileAccess::sweep_skips`] tells of it or
    /// of a workspace stacked on it: restacking runs Git there, which may be
    /// in another directory. One the sweep removed since the listing is
    /// passed over.
    async fn pr_sweep_skips(&self, listed: &Workspace) -> Result<bool> {
        if self
            .file_access
            .sweep_skips(&self.notifications, &listed.path)
            .await
        {
            return Ok(true);
        }
        for stacked in &listed.stacked_worktrees {
            if self
                .file_access
                .sweep_skips(&self.notifications, &stacked.worktree.path)
                .await
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The `listed` workspace, read again under its item claim and those of the
    /// workspaces stacked on it, while it is ready. One that had a workspace
    /// stacked on it since the listing waits for the next sweep.
    async fn claim_for_pr_sweep(&self, listed: &Workspace) -> Result<Option<(Workspace, Claim)>> {
        let guard = self.claim_stack(listed).await?;
        let Some(workspace) = self
            .spaces
            .find_space(&listed.id)
            .await?
            .and_then(|space| space.into_workspace().ok())
        else {
            return Ok(None);
        };
        Ok(ready_for_sweep(&workspace, listed).then_some((workspace, guard)))
    }

    async fn claim_stack(&self, base: &Workspace) -> Result<Claim> {
        let stacked = (base.stacked_worktrees.iter()).flat_map(|stacked| &stacked.writers);
        let ids = stacked.map(|writer| &writer.id).chain([&base.id]);
        self.claims.space_items(ids).await
    }

    /// Advance the workspace's stack and remove it once its watched PRs are
    /// complete. The caller holds its item claim and those of the workspaces
    /// stacked on it.
    async fn sweep_workspace_prs(&self, workspace: &Workspace) -> Result<()> {
        let mut registration = match self.links.pr_registration(&workspace.id) {
            Ok(Some(registration)) => registration,
            Ok(None) => return Ok(()),
            Err(error) => {
                let cleanup = Cleanup::Pr {
                    acknowledged: false,
                };
                return (self.spaces.announce_removal(
                    self,
                    workspace,
                    cleanup,
                    &Err::<(), _>(error),
                ))
                .await;
            }
        };
        // A base stays until its stacked workspaces moved; a failure retries next sweep.
        let restacked = self
            .links
            .advance_stack(self, workspace, &registration.kind)
            .await;
        if let Ok(Some(error)) = &restacked {
            registration.error = Some(format!("{STACK_ERROR}: {error:#}"));
            self.save_registration(&workspace.id, &registration).await?;
            return Ok(());
        }
        // A repository that disabled PR cleanup keeps its watches waiting;
        // unreadable config is recorded like a failed lookup.
        let settings = self.repositories.workspace_settings(self, workspace).await;
        if restacked.is_ok()
            && settings
                .as_ref()
                .is_ok_and(|settings| !settings.cleanup.pr.enabled)
        {
            // This sweep resolved any stored stack error; others stay.
            if registration
                .error
                .as_deref()
                .is_some_and(|error| error.starts_with(STACK_ERROR))
            {
                registration.error = None;
                self.save_registration(&workspace.id, &registration).await?;
            }
            return Ok(());
        }
        // `Ok(true)` once the workspace is removed; `Ok(false)` while the PR is open.
        let result: Result<bool> = async {
            restacked.context(STACK_ERROR)?;
            settings?;
            let verified = async {
                self.spaces.verify_worktree(self, workspace).await?;
                current_head(workspace).await
            };
            let head = self
                .file_access
                .checked(&self.notifications, &workspace.path, verified)
                .await?;
            if !self
                .confirm_pr_completion(workspace, &mut registration.kind, &head)
                .await?
            {
                return Ok(false);
            }
            // A merge only the forge has shown yet has its runs looked up
            // once the next poll records it, which then keeps the space.
            if self
                .spaces
                .keep_reason(self, &workspace.id)
                .await?
                .is_some()
                || !self.spaces.completion_allows_cleanup(workspace).await?
                || self.links.merge_unseen(self, &workspace.id).await?
            {
                return Ok(false);
            }
            self.spaces
                .remove_merged(self, &SpaceSelector::id(&workspace.id), &head)
                .await
        }
        .await;
        if !matches!(result, Ok(false)) {
            let acknowledged =
                matches!(registration.kind, RegistrationKind::Acknowledgement { .. });
            let cleanup = Cleanup::Pr { acknowledged };
            self.spaces
                .announce_removal(self, workspace, cleanup, &result)
                .await?;
        }
        registration.error = result.err().map(|error| format!("{error:#}"));
        self.save_registration(&workspace.id, &registration).await?;
        Ok(())
    }

    async fn save_registration(&self, id: &SpaceId, registration: &Registration) -> Result<()> {
        let (id, registration) = (id.to_owned(), registration.clone());
        self.store
            .write(move |db| {
                shoal_links::pr::update_registration(db, &id, &registration);
                Ok(())
            })
            .await
    }

    async fn confirm_pr_completion(
        &self,
        workspace: &Workspace,
        kind: &mut RegistrationKind,
        head: &CommitId,
    ) -> Result<bool> {
        match kind {
            RegistrationKind::Acknowledgement { head: acknowledged } => {
                ensure!(
                    acknowledged == head,
                    "HEAD changed after the merge acknowledgement; retaining workspace"
                );
            }
            RegistrationKind::Watch { urls, merged_head } => {
                if let Some(confirmed) = merged_head {
                    ensure!(
                        confirmed == head,
                        "HEAD changed after the watched PRs completed; retaining workspace"
                    );
                    return Ok(true);
                }
                // Only an explicit done is waited on; merged cleanup covers the rest.
                let Some(completion) = self.spaces.completion(&workspace.id).await? else {
                    return Ok(false);
                };
                if !self.all_prs_merged(workspace, urls, head).await? {
                    return Ok(false);
                }
                ensure!(
                    completion.head == *head,
                    "HEAD changed after the assignment was marked done; retaining workspace"
                );
                // The latch prevents repeated forge queries.
                *merged_head = Some(head.to_owned());
            }
        }
        Ok(true)
    }

    async fn all_prs_merged(
        &self,
        workspace: &Workspace,
        urls: &[ItemRef],
        head: &CommitId,
    ) -> Result<bool> {
        let mut contains_head = false;
        for url in urls {
            let (forge, pull) = self
                .links
                .pr_forge(&workspace.path, &url.clone().into())
                .await?;
            let account = self.forges.user_account();
            let Some(commits) = forge.merged_commits(&account, pull.pull()?).await? else {
                return Ok(false);
            };
            contains_head |= commits.iter().any(|commit| commit == head);
        }
        if contains_head {
            return Ok(true);
        }
        // A branch rebased after its PR merged has new commits for the same changes.
        let merged = self
            .spaces
            .default_branch_has_head(self, workspace)
            .await
            .context("merged PRs do not contain HEAD; could not check the default branch")?;
        ensure!(
            merged,
            "merged PRs do not contain HEAD and the default branch lacks its changes; retaining workspace"
        );
        Ok(true)
    }
}

/// Whether the base is ready and nothing was stacked on it since `listed`.
fn ready_for_sweep(base: &Workspace, listed: &Workspace) -> bool {
    let unchanged =
        (base.stacked_worktrees.iter()).all(|stacked| listed.stacked_worktrees.contains(stacked));
    unchanged && base.state == crate::state::WorkspaceState::Ready
}

/// Look up each watched PR concurrently from the workspace's origin
/// `remote`, as read from its worktree; a failure stays on its PR.
pub(crate) async fn watched(
    hosts: &ForgeHosts<'_>,
    account: &Account,
    remote: &Result<Option<String>>,
    registration: Option<&Registration>,
) -> Vec<PrStatus> {
    let Some(Registration {
        kind: RegistrationKind::Watch { urls, .. },
        ..
    }) = registration
    else {
        return Vec::new();
    };
    let forge = async {
        let remote = origin(remote, "PR lookup needs an origin remote")?;
        ForgeRepo::resolve(remote, hosts).await
    }
    .await;
    match forge {
        Ok(forge) => {
            futures_util::future::join_all(urls.iter().map(|url| forge.pr_status(account, url)))
                .await
        }
        Err(error) => urls
            .iter()
            .map(|url| PrStatus::failed(url.clone(), &error))
            .collect(),
    }
}

/// The origin `remote` a worktree read gave, or why a lookup that needs it
/// fails, saying `missing` when the worktree has none.
pub(crate) fn origin<'a>(
    remote: &'a Result<Option<String>>,
    missing: &'static str,
) -> Result<&'a str> {
    match remote {
        Ok(remote) => remote.as_deref().context(missing),
        Err(error) => Err(anyhow::anyhow!("{error:#}")),
    }
}
