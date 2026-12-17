use anyhow::{Context, Result, ensure};
use shoal_daemon_base::callers::Caller;
use shoal_forge::{
    ci::workflow::is_workflow_url, repo::default_branch::DefaultBranchRequests,
    transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        link::{LinkKind, Selection},
        reference::{ItemInput, ItemRef},
    },
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{model::Workspace, protocol::RepoTarget, space_names::SpaceSelector};

use crate::{
    Links,
    daemon::Daemon,
    forges,
    place::{Access, Place},
    target::ForgeTarget,
};

pub const ELSEWHERE: &str = "workspace processes watch only CI runs of their own repository";

pub(crate) struct RunPlace {
    pub target: ForgeTarget,
    forge: ForgeRepo,
    pub account: Account,
}

impl RunPlace {
    pub fn forge(&self) -> &ForgeRepo {
        &self.forge
    }

    pub fn own_workspace(&self) -> Option<Workspace> {
        self.target.own_place().and_then(Place::workspace)
    }

    pub fn repository_id(&self) -> Option<&RepositoryId> {
        self.target.own_place().map(Place::repository_id)
    }

    pub fn space_id(&self) -> Option<&SpaceId> {
        self.target.origin.as_ref().and_then(Place::space_id)
    }

    pub async fn run_branch(&self, named: Option<String>) -> Result<String> {
        if let Some(branch) = named {
            return Ok(branch);
        }
        match self.own_workspace() {
            Some(workspace) => Ok((workspace
                .require_branch("a CI run without --branch")?
                .to_owned())
            .into()),
            None => (self.forge().default_branch(&self.account).await).with_context(|| {
                format!(
                    "could not read the default branch of {}; name one with --branch",
                    self.forge().repository_url()
                )
            }),
        }
    }
}

impl Links {
    pub(crate) async fn run_place(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        named: Option<ForgeRepo>,
        access: Access,
        caller: &Caller,
    ) -> Result<RunPlace> {
        let target = (self.forge_target(daemon, target, named, access, caller)).await?;
        let account = self.target_account(&target, access, caller);
        let forge = target.forge()?.clone();
        Ok(RunPlace {
            target,
            forge,
            account,
        })
    }

    pub(crate) async fn named_run(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: &ItemInput,
        access: Access,
        caller: &Caller,
    ) -> Result<(RunPlace, ItemRef)> {
        let named = forges::of_input(&self.forges, input).await?;
        let place = (self.run_place(daemon, target, named, access, caller)).await?;
        let run = ItemRef::in_repository(place.forge(), LinkKind::Ci, input)?;
        Ok((place, run))
    }

    pub(crate) async fn workflow_place(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: Option<String>,
        caller: &Caller,
    ) -> Result<(RunPlace, Option<String>, Option<String>)> {
        let Some(url) = input.as_deref().filter(|input| is_workflow_url(input)) else {
            let place = (self.run_place(daemon, target, None, Access::Change, caller)).await?;
            return Ok((place, input, None));
        };
        let (named, link) = self.forges.workflow_forge(url).await?;
        let place = self.run_place(daemon, target, Some(named), Access::Change, caller);
        Ok((place.await?, Some(link.workflow), link.branch))
    }

    pub async fn ensure_own_repository_run(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        selection: &Selection,
    ) -> Result<()> {
        let (Some(LinkKind::Ci), Some(input)) = (selection.kind, selection.input.as_ref()) else {
            return Ok(());
        };
        let Some(named) = forges::of_input(&self.forges, input).await? else {
            return Ok(());
        };
        if daemon
            .spaces()
            .space(selector)
            .await?
            .repository_id()
            .cloned()
            .as_ref()
            .is_none()
        {
            return Ok(());
        }
        let space = self.link_space(daemon, selector).await?;
        ensure!(
            named == forges::of_space(&self.forges, &space).await?,
            ELSEWHERE
        );
        Ok(())
    }
}
