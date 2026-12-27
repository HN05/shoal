use anyhow::Result;
use shoal_protocol::entities::Resolved;

use crate::connection::{Daemon, Prepared, pages, request};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::reach::Question;
use shoal_protocol::{
    hub::MachineSelector,
    model::{
        Access, DirectoryChange, DirectoryTarget, EnteredWorktree, Everywhere, FoundSpaces,
        GivenAccess, HiddenSpaces, ListedWorktree, Located, Space, SpaceOffer, SpaceTarget, Spaces,
        Updated, WorktreeHold, WorktreeSelector,
    },
    protocol::{Operation, SpaceChange, SpaceMethod},
    removal::WorktreeRelease,
    scope_tokens::ScopeToken,
    space_names::SpaceSelector,
    status::StatusAnswer,
};
use std::collections::BTreeMap;

/// The spaces for which the caller answers yes to `question`, running or
/// stopped, its own first.
pub async fn list(daemon: &impl Daemon, question: Question) -> Result<Spaces> {
    let spaces: Vec<Space> = request(daemon, SpaceMethod::ListSpaces { question }).await?;
    Ok(Spaces(spaces))
}

pub async fn present_space(
    daemon: &impl Daemon,
    selector: &SpaceSelector,
    question: Question,
) -> Result<Option<Space>> {
    Ok(list(daemon, question).await?.find(selector))
}

/// The spaces on every machine for which the caller answers yes to
/// `question`: this machine's, unless not `here`, with space 0 where
/// `hidden` shows it, and the other joined machines' as the hub lists them,
/// or why the hub could not be asked, with those the caller controls.
pub async fn everywhere(
    daemon: &impl Daemon,
    here: bool,
    hidden: HiddenSpaces,
    question: Question,
) -> Result<Everywhere> {
    let method = SpaceMethod::ListSpacesEverywhere {
        here,
        question,
        hidden,
        acting: None,
    };
    Everywhere::from_parts(pages(daemon, method).await?)
}

/// How `acting`, the request a picker offers spaces for, judges each space
/// the caller reads, each by the daemon of the machine it runs on. Returns
/// the other machines' spaces as [`everywhere`] lists them. This machine's
/// spaces are judged but not listed, since the picker lists them itself.
pub async fn offered(daemon: &impl Daemon, acting: Operation) -> Result<Everywhere> {
    let acting = Some(Box::new(acting));
    let method = SpaceMethod::ListSpacesEverywhere {
        here: false,
        question: Question::Read,
        hidden: HiddenSpaces::Left,
        acting,
    };
    Everywhere::from_parts(pages(daemon, method).await?)
}

pub async fn judged_here(daemon: &impl Daemon, acting: Operation) -> Result<Vec<SpaceOffer>> {
    let acting = Box::new(acting);
    pages(daemon, SpaceMethod::JudgeSpaces { acting }).await
}

/// What stands for the space a picker is about to pick in the request it
/// sends [`offered`], whose daemons judge each space by what that request
/// does and never resolve this one.
pub fn picking() -> SpaceSelector {
    SpaceSelector::Number(shoal_ids::space_ids::SpaceNumber::new(0))
}

/// The spaces `spaces` name, or with `machines` every space of those joined
/// machines, with those below each on every machine when `below`, each
/// after the space above it and with where it runs.
pub async fn select(
    daemon: &impl Daemon,
    spaces: Vec<SpaceSelector>,
    machines: Vec<MachineSelector>,
    below: bool,
) -> Result<Vec<Located>> {
    let method = SpaceMethod::SelectSpaces {
        spaces,
        machines,
        below,
    };
    request(daemon, method).await
}

/// A new scope token that acts for `space` until [`revoke_scope`] revokes
/// it or the space is removed.
pub fn issue_scope(space: SpaceSelector) -> Prepared<ScopeToken> {
    Prepared::new(SpaceMethod::IssueScope { space })
}

pub fn revoke_scope(space: SpaceSelector, token: ScopeToken) -> Prepared<()> {
    Prepared::new(SpaceMethod::RevokeScope { space, token })
}

/// The variables `space` gives its processes, without a scope token, as a
/// shell sets them: a preset's directories go first on the configured PATH,
/// or else on `inherited`.
pub async fn environment(
    daemon: &impl Daemon,
    space: SpaceSelector,
    inherited: Option<std::ffi::OsString>,
) -> Result<BTreeMap<String, String>> {
    let values = request(daemon, SpaceMethod::SpaceEnvironment { space }).await?;
    shoal_protocol::env::export_configured(values, inherited)
}

pub fn set_worktree_access(
    space: SpaceSelector,
    worktree: WorktreeSelector,
    access: Access,
    hold: Option<WorktreeHold>,
) -> Prepared<Box<GivenAccess>> {
    Prepared::new(SpaceMethod::SetWorktreeAccess {
        space,
        worktree,
        access,
        hold,
    })
}

pub fn release_worktree(
    space: SpaceSelector,
    worktree: WorktreeSelector,
) -> Prepared<WorktreeRelease> {
    Prepared::new(SpaceMethod::ReleaseWorktree { space, worktree })
}

pub fn list_worktrees() -> Prepared<Vec<ListedWorktree>> {
    Prepared::new(SpaceMethod::ListWorktrees)
}

pub fn change_directory(to: DirectoryTarget) -> Prepared<DirectoryChange> {
    Prepared::new(SpaceMethod::ChangeDirectory { to })
}

pub fn enter_worktree(worktree: WorktreeSelector) -> Prepared<Box<EnteredWorktree>> {
    Prepared::new(SpaceMethod::EnterWorktree { worktree })
}

pub fn set_space(space: SpaceSelector, change: SpaceChange) -> Prepared<Updated> {
    Prepared::new(SpaceMethod::SetSpace { space, change })
}

/// Move `space`, with the spaces below it, below `parent`, or to the top
/// level for space 0.
pub fn reparent_space(
    space: SpaceSelector,
    parent: SpaceSelector,
) -> Prepared<Box<shoal_protocol::model::Reparented>> {
    Prepared::new(SpaceMethod::ReparentSpace { space, parent })
}

/// Where the space `space` names runs: here, with its record, or on the
/// other joined machine the hub lists it on.
pub async fn locate(daemon: &impl Daemon, space: SpaceSelector) -> Result<Located> {
    let located: Box<Located> = request(daemon, SpaceMethod::LocateSpace { space }).await?;
    Ok(*located)
}

/// The entity `selector` names that the caller reads, where an item without
/// its owner takes the one of the space `space`, else the caller's own.
pub async fn resolve(
    daemon: &impl Daemon,
    selector: shoal_selectors::Selector,
    space: Option<SpaceSelector>,
) -> Result<Resolved> {
    let resolved: Box<Resolved> = request(daemon, SpaceMethod::Resolve { selector, space }).await?;
    Ok(*resolved)
}

pub async fn containing_worktree(
    daemon: &impl Daemon,
    directory: std::path::PathBuf,
    selected: Option<SpaceSelector>,
) -> Result<Option<(SpaceId, shoal_ids::space_ids::SpaceNumber)>> {
    request(
        daemon,
        SpaceMethod::ContainingWorktree {
            directory,
            selected,
        },
    )
    .await
}

/// Who sets up the worktree `worktree` names, as the caller asks.
pub async fn worktree_setup(
    daemon: &impl Daemon,
    worktree: shoal_protocol::model::WorktreeSelector,
) -> Result<shoal_protocol::model::WorktreeSetup> {
    let setup: Box<shoal_protocol::model::WorktreeSetup> =
        request(daemon, SpaceMethod::WorktreeSetup { worktree }).await?;
    Ok(*setup)
}

/// The worktree `worktree` names, else the innermost that contains
/// `directory`.
pub async fn find_worktree(
    daemon: &impl Daemon,
    worktree: Option<shoal_protocol::model::WorktreeSelector>,
    directory: Option<std::path::PathBuf>,
) -> Result<Option<shoal_protocol::model::WorktreeRef>> {
    request(
        daemon,
        SpaceMethod::FindWorktree {
            worktree,
            directory,
        },
    )
    .await
}

/// The entity `current` names for the caller, whose working directory is
/// `directory`, as the daemon resolves it.
pub async fn resolve_current(
    daemon: &impl Daemon,
    current: shoal_selectors::Current,
    directory: Option<std::path::PathBuf>,
) -> Result<Resolved> {
    let method = SpaceMethod::ResolveCurrent { current, directory };
    let resolved: Box<Resolved> = request(daemon, method).await?;
    Ok(*resolved)
}

/// The page `page` of what `selectors` name together that the caller
/// reads, where an item without its owner takes the one of the space
/// `space`, else the caller's own.
pub async fn resolve_set(
    daemon: &impl Daemon,
    selectors: Vec<shoal_selectors::Query>,
    space: Option<SpaceSelector>,
    page: shoal_protocol::entities::Page,
) -> Result<shoal_protocol::entities::Members> {
    let method = SpaceMethod::ResolveSet {
        selectors,
        space,
        page,
    };
    let members: Box<shoal_protocol::entities::Members> = request(daemon, method).await?;
    Ok(*members)
}

pub async fn status_lines(
    daemon: &impl Daemon,
    selectors: Vec<shoal_selectors::Query>,
    space: Option<SpaceSelector>,
    page: shoal_protocol::entities::Page,
) -> Result<shoal_protocol::status_lines::StatusLines> {
    let method = SpaceMethod::StatusLines {
        selectors,
        space,
        page,
    };
    let lines: Box<shoal_protocol::status_lines::StatusLines> = request(daemon, method).await?;
    Ok(*lines)
}

/// The entities of `kinds` that complete a selector after `owner`, or
/// without one in the context of the space `space`, whose items are those
/// of the registered repository `repository` where it names one.
pub async fn selector_candidates(
    daemon: &impl Daemon,
    kinds: Vec<shoal_selectors::Kind>,
    owner: Option<shoal_selectors::Selector>,
    space: Option<SpaceSelector>,
    repository: Option<shoal_protocol::repository::Selector>,
) -> Result<Vec<shoal_protocol::entities::Candidate>> {
    let method = SpaceMethod::SelectorCandidates {
        kinds,
        owner,
        space,
        repository,
    };
    request(daemon, method).await
}

/// What a message selects the space `id` by: its number while a machine of
/// the hub has it, else its ID, as
/// [Numbers](../../../docs/design/spaces.md#numbers) says.
pub async fn shown(daemon: &impl Daemon, id: &SpaceId) -> SpaceSelector {
    let located = locate(daemon, SpaceSelector::id(id)).await;
    SpaceSelector::shown(id, located.ok().map(|space| space.number()))
}

pub async fn find_spaces(daemon: &impl Daemon, target: SpaceTarget) -> Result<FoundSpaces> {
    request(daemon, SpaceMethod::FindSpaces { target }).await
}

/// What `space` is doing: its links, agents, leases and assignment, from
/// the machine that runs it, or what that machine last reported while it
/// is offline.
pub fn status(space: SpaceSelector) -> Prepared<StatusAnswer> {
    Prepared::new(SpaceMethod::SpaceStatus { space })
}

/// `space` once the directory its agent works in is found on this machine,
/// for a shell or an app to enter it.
pub fn enter(space: SpaceSelector) -> Prepared<Box<Space>> {
    Prepared::new(SpaceMethod::EnterSpace { space })
}

#[cfg(test)]
mod tests;
