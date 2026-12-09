//! A launch on a CI run: reading the run before the start is placed settles
//! the launch into the start the run names, its PR's, its branch's, or one
//! without a worktree. The run is linked to the space once the start has one.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::launches::{Launch, StartTarget};
use shoal_protocol::protocol::ItemContext;
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::BranchName;

use crate::{
    forge::{
        ci::run_action::Run,
        items::{
            link::LinkKind,
            reference::{ItemInput, ItemRef},
        },
    },
    git::{self, default_branch::DefaultBranchLookup},
    model::Repository,
    scope::Caller,
};
use shoal_core::launches::{
    self,
    run::{RunStart, ensure_run_fits, named_run},
};

impl Spaces {
    /// The run is read in its registered repository, which the launch must
    /// not name otherwise. A mode that opens no worktree starts without one;
    /// otherwise [`RunStart`] says where it starts.
    pub(super) async fn settle_launch_run(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        caller: &Caller,
    ) -> Result<()> {
        let Some(input) = named_run(launch)? else {
            return Ok(());
        };
        ensure_run_fits(launch)?;
        let repo = self.run_repository(daemon, launch, &input, caller).await?;
        let context = self.run_context(&repo, caller).await?;
        let run = daemon.items().launch_run(&context, &input, caller).await?;
        let url = ItemRef::parse_kind(LinkKind::Ci, &run.url)?;
        crate::launches::repository::ensure_link_in(&repo, Some(url.repository())).await?;
        let start = match self.mode_opens_worktree(daemon, launch, caller).await? {
            false => RunStart::Unbranched,
            true => {
                let forge = self.forges.item_forge(&url).await?;
                RunStart::of(&forge, &run, pushed_branch(&repo, &run).await?)?
            }
        };
        launches::run::settle(launch, (url, &run), start, repo.id.to_string())
    }

    /// The one it names with `--repo` or positionally, else that of the
    /// run's URL, or for the number in it the one the start inherits.
    async fn run_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        input: &ItemInput,
        caller: &Caller,
    ) -> Result<Repository> {
        let repos = daemon.repositories().all().await?;
        if let Some(named) = named_repository(launch) {
            let directory = launch.directory.as_deref();
            let selector = crate::repository::named_in(named.clone(), directory)?;
            return Ok(
                crate::repository::select(&repos, selector, &shoal_git::origins())
                    .await?
                    .clone(),
            );
        }
        match input {
            ItemInput::Url(run) => {
                let retry = "shoal start <run-url> --repo <repository>";
                let origins = crate::git::origins();
                let repo = crate::repository::with_remote(
                    &repos,
                    run.repository().clone(),
                    retry,
                    &origins,
                );
                Ok(repo.await?.clone())
            }
            ItemInput::Number(number) => {
                let state = self.launch_state(daemon, launch, caller).await?;
                let inherited =
                    crate::launches::repository::inherited_repository(&state, launch).await?;
                inherited.with_context(|| {
                    let run = LinkKind::Ci.selector(*number);
                    format!(
                        "no current registered repository has {run}; pass --repo or the run's URL"
                    )
                })
            }
        }
    }

    /// From the caller's own space, whose repository decides whether the run
    /// is its own to link, acting in `repo` where that space has none. For
    /// the user, from `repo`'s checkout.
    async fn run_context(&self, repo: &Repository, caller: &Caller) -> Result<ItemContext> {
        // Space 0, the root, has no items of its own.
        let Some(id) = caller.space_id.clone().unless_root() else {
            return Ok(ItemContext::Checkout(repo.id.clone()));
        };
        let own = self.find_space(&id).await?;
        let without = own.is_none_or(|space| space.repository_id().is_none());
        Ok(ItemContext::Space {
            space: SpaceSelector::id(&id),
            repository: without.then(|| repo.id.clone()),
        })
    }

    /// The default mode opens one.
    async fn mode_opens_worktree(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<bool> {
        let Some(mode) = &launch.mode else {
            return Ok(true);
        };
        let launched = self.launch_mode_space(daemon, launch, mode, caller).await?;
        Ok(launched.space.worktree)
    }

    /// Links it as related. The space started whatever happens here, so a
    /// failure joins the start's `warnings`.
    pub(super) async fn link_launch_run(
        &self,
        daemon: &dyn Daemon,
        run: Option<ItemRef>,
        (id, warnings): (&SpaceId, &mut Vec<String>),
        caller: &Caller,
    ) {
        let Some(run) = run else {
            return;
        };
        let space = SpaceSelector::id(id);
        if let Err(error) = daemon.links().link_related_run(&space, &run, caller).await {
            warnings.push(format!(
                "could not link {run}: {error:#}; link it with shoal link {run} related"
            ));
        }
    }
}

fn named_repository(launch: &Launch) -> Option<&String> {
    let positional = match &launch.target {
        Some(StartTarget::Repository(named) | StartTarget::Number(named)) => Some(named),
        _ => None,
    };
    launch.repository.as_ref().or(positional)
}

/// Only where it ran for no PR and the remote has the branch. None for a
/// tag, which a forge reports in a branch's place.
async fn pushed_branch(repo: &Repository, run: &Run) -> Result<Option<String>> {
    let default = git::default_branch::resolve(&repo.path, DefaultBranchLookup::Cached).await?;
    let Some(other) = RunStart::other_ref(run, default.as_str()) else {
        return Ok(None);
    };
    let branch = BranchName::from(other);
    let pushed = git::remote_has_branch(&repo.path, "origin", &branch).await?;
    Ok(pushed.then(|| other.to_owned()))
}
