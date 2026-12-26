//! A space's access to worktrees: reading or writing one, holding it and
//! releasing it, the worktrees with the spaces that reach them, and removing
//! one for every space.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, removal, spaces};
use shoal_protocol::{
    model::{Access, GivenAccess, ListedWorktree, WorktreeHold, WorktreeSelector},
    protocol::ErrorCode,
    removal::{WorktreeGoes, WorktreeRelease},
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// Give the space `space`, else the caller's own, read access to the
/// worktree `worktree`, as `w12`. With `hold`, it also holds the worktree,
/// for `reason` if given, so the worktree stays until it releases it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Read {
    pub worktree: String,
    #[serde(default)]
    pub hold: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Read {
    const NAME: &'static str = "shoal/worktrees/read";
    const CLIENT: Option<&'static str> = Some("shoal_client::spaces::set_worktree_access");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("worktree");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = GivenAccess;
}

impl Method for Read {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<GivenAccess> {
        let hold = held(self.hold, self.reason)?;
        give(context, (self.space, &self.worktree), Access::Read, hold).await
    }
}

/// Give the space `space`, else the caller's own, write access to the
/// worktree `worktree`, as `w12`, with a hold for `reason` if given, unless
/// `hold` is false.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Write {
    pub worktree: String,
    #[serde(default = "holds")]
    pub hold: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

fn holds() -> bool {
    true
}

impl Declaration for Write {
    const NAME: &'static str = "shoal/worktrees/write";
    const CLIENT: Option<&'static str> = Some("shoal_client::spaces::set_worktree_access");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("worktree");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = GivenAccess;
}

impl Method for Write {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<GivenAccess> {
        let hold = held(self.hold, self.reason)?;
        give(context, (self.space, &self.worktree), Access::Write, hold).await
    }
}

/// End the access of the space `space`, else the caller's own, to the
/// worktree `worktree`, as `w12`, and its hold. Releasing the last hold of
/// a worktree no space works in removes the worktree, which the result
/// reports and `shoal restore` with the worktree's number undoes.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub worktree: String,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Release {
    const NAME: &'static str = "shoal/worktrees/release";
    const CLIENT: Option<&'static str> = Some("shoal_client::spaces::release_worktree");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("worktree");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = WorktreeRelease;
}

impl Method for Release {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<WorktreeRelease> {
        let worktree = selected(&self.worktree)?;
        let space = current::own_space(context, self.space).await?;
        spaces::release_worktree(space, worktree)
            .send(&context.daemon)
            .await
    }
}

/// This machine's worktrees, each with the spaces that have access to it,
/// their access and holds, and whether they work there.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {}

impl Declaration for List {
    const NAME: &'static str = "shoal/worktrees/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::spaces::list_worktrees");
    const EFFECT: Effect = Effect::Read;
    type Result = Vec<ListedWorktree>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<ListedWorktree>> {
        spaces::list_worktrees().send(&context.daemon).await
    }
}

/// Remove the worktree `worktree`, as `w12`, for every space that has it;
/// an agent working there carries on in the repository's checkout.
/// `shoal restore` with the worktree's number brings it back.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Remove {
    pub worktree: String,
}

impl Declaration for Remove {
    const NAME: &'static str = "shoal/worktrees/remove";
    const CLIENT: Option<&'static str> = Some("shoal_client::removal::remove_worktree");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("worktree");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = WorktreeGoes;
}

impl Method for Remove {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<WorktreeGoes> {
        let removing = removal::remove_worktree(selected(&self.worktree)?);
        removing.send(&context.daemon).await
    }
}

async fn give<D: Daemon>(
    context: &Context<D>,
    (space, worktree): (Option<SpaceSelector>, &str),
    access: Access,
    hold: Option<WorktreeHold>,
) -> anyhow::Result<GivenAccess> {
    let worktree = selected(worktree)?;
    let space = current::own_space(context, space).await?;
    let given = spaces::set_worktree_access(space, worktree, access, hold);
    Ok(*given.send(&context.daemon).await?)
}

fn held(hold: bool, reason: Option<String>) -> anyhow::Result<Option<WorktreeHold>> {
    if !hold && reason.is_some() {
        return Err(current::invalid(
            "`reason` says why the space holds the worktree, so it needs `hold`".to_owned(),
        ));
    }
    Ok(hold.then_some(WorktreeHold { reason }))
}

fn selected(worktree: &str) -> anyhow::Result<WorktreeSelector> {
    (worktree.parse()).map_err(|error: anyhow::Error| current::invalid(format!("{error:#}")))
}
