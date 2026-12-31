//! The daemon's answers to [`SpaceMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::callers::reach::{Question, Reading};
use tokio::net::UnixStream;

use super::super::{
    Manager,
    answer::{Answer, OperationGuard},
    scope::{Caller, Need, Scoped, confine_access, confine_target, denied},
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{self, Body, ErrorCode, Response, SpaceMethod};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::{
    events::EventCursor,
    model::{AskedReplica, Everywhere, ListedWorktree},
    scope_tokens::ScopeToken,
    space_names::SpaceSelector,
};
use shoal_spaces::spaces::following::bodies::BodyAt;

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: SpaceMethod,
    caller: &Caller,
    scope: Option<&ScopeToken>,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        SpaceMethod::WatchSpaceEvents { after, follow } => {
            let manager = manager.clone();
            return Ok(Answer::connection(move |stream, request_id, guard| {
                watch_space_events(stream, request_id, manager, after, follow, guard)
            }));
        }
        SpaceMethod::SpaceLog {
            space,
            filter,
            limit,
        } => {
            let log = manager.log(space.as_ref(), filter, limit).await;
            return Ok(Answer::pages(log, Body::LogEntries));
        }
        SpaceMethod::ListSpaces { question } => Body::Spaces(
            manager
                .spaces
                .listed_spaces(&**manager, caller, question)
                .await?,
        ),
        SpaceMethod::JudgeSpaces { acting } => {
            let offers = manager
                .spaces
                .offers_here(&**manager, caller, &acting)
                .await;
            return Ok(Answer::pages(offers, Body::SpaceOffers));
        }
        SpaceMethod::ListSpacesEverywhere {
            here,
            question,
            hidden,
            acting,
        } => {
            let (acting, here) = (acting.as_deref(), here.then_some(hidden));
            let everywhere = manager
                .spaces
                .spaces_everywhere(&**manager, caller, here, question, acting)
                .await;
            let parts = everywhere.map(Everywhere::into_parts);
            return Ok(Answer::pages(parts, Body::SpacesEverywhere));
        }
        SpaceMethod::Resolve { selector, space } => {
            let context = resolution_context(manager, caller, space.as_ref()).await?;
            let resolved =
                shoal_resolver::resolve(&**manager, caller, context.as_ref(), selector).await?;
            Body::Resolved(Box::new(resolved))
        }
        SpaceMethod::ContainingWorktree {
            directory,
            selected,
        } => Body::ContainingWorktree(
            shoal_resolver::containing_worktree(&**manager, caller, &directory, selected.as_ref())
                .await?,
        ),
        SpaceMethod::FindWorktree {
            worktree,
            directory,
        } => {
            let found = match (worktree, directory) {
                (Some(worktree), _) => Some(manager.spaces.selected_worktree(&worktree)?),
                (None, Some(directory)) => manager.spaces.worktree_containing(&directory),
                (None, None) => None,
            };
            if let Some(found) = &found {
                (manager.coordination)
                    .ensure_worktree(
                        &**manager,
                        caller,
                        &found.id,
                        Question::Read,
                        format!("you cannot read {}", found.label()),
                    )
                    .await?;
            }
            Body::Worktree(found)
        }
        SpaceMethod::WorktreeSetup { worktree } => {
            let setup = (manager.spaces).setup_of(&**manager, caller, &worktree);
            Body::WorktreeSetup(Box::new(setup.await?))
        }
        SpaceMethod::CheckWorktreeAccess { worktree, access } => {
            (manager.spaces)
                .check_home_access(&**manager, caller, &worktree, access)
                .await?;
            Body::Ok
        }
        SpaceMethod::ResolveCurrent { current, directory } => {
            let resolved =
                shoal_resolver::resolve_current(&**manager, caller, directory.as_deref(), current);
            Body::Resolved(Box::new(resolved.await?))
        }
        SpaceMethod::ResolveSet {
            selectors,
            space,
            page,
        } => {
            let context = resolution_context(manager, caller, space.as_ref()).await?;
            let members = shoal_resolver::resolve_set(
                &**manager,
                caller,
                context.as_ref(),
                &selectors,
                &page,
            );
            Body::Members(Box::new(members.await?))
        }
        SpaceMethod::StatusLines {
            selectors,
            space,
            page,
        } => {
            let context = resolution_context(manager, caller, space.as_ref()).await?;
            let lines = shoal_resolver::status_lines(
                &**manager,
                caller,
                context.as_ref(),
                &selectors,
                &page,
            );
            Body::StatusLines(Box::new(lines.await?))
        }
        SpaceMethod::SelectorCandidates {
            kinds,
            owner,
            space,
            repository,
        } => {
            let context = resolution_context(manager, caller, space.as_ref()).await?;
            let repository = match repository {
                Some(selector) => Some(manager.repositories.repository(selector).await?.id),
                None => None,
            };
            let asked = crate::daemon::selector_candidates::Asked {
                kinds: &kinds,
                owner,
                context: context.as_ref(),
                repository,
            };
            Body::SelectorCandidates(manager.selector_candidates(caller, asked).await?)
        }
        SpaceMethod::LocateSpace { space } => Body::LocatedSpace(Box::new(
            manager
                .spaces
                .locate_space(&**manager, caller, &space)
                .await?,
        )),
        SpaceMethod::SelectSpaces {
            spaces,
            machines,
            below,
        } => Body::LocatedSpaces(
            manager
                .spaces
                .select_spaces(&**manager, caller, &spaces, &machines, below)
                .await?,
        ),
        SpaceMethod::FindSpaces { target } => Body::FoundSpaces(
            manager
                .spaces
                .find_spaces(&**manager, caller, &target)
                .await?,
        ),
        SpaceMethod::SetSpace { space, change } => Body::UpdatedSpace(
            manager
                .spaces
                .set_space(&**manager, caller, &space, change)
                .await?,
        ),
        SpaceMethod::ReparentSpace { space, parent } => Body::Reparented(Box::new(
            manager
                .spaces
                .reparent_space(&**manager, &space, &parent, caller)
                .await?,
        )),
        SpaceMethod::SetWorktreeAccess {
            space,
            worktree,
            access,
            hold,
        } => {
            let space = manager.spaces.select_space_id(&space).await?;
            let daemon: Arc<dyn shoal_spaces::daemon::Daemon> = manager.clone();
            let giving = (access, hold);
            let given =
                (manager.spaces).give_worktree_access(&daemon, &space, &worktree, giving, caller);
            Body::GivenAccess(Box::new(given.await?))
        }
        SpaceMethod::ReleaseWorktree { space, worktree } => {
            let space = manager.spaces.select_space_id(&space).await?;
            let worktree = manager.spaces.selected_worktree(&worktree)?.id;
            let released = (manager.spaces).release_worktree(&**manager, &space, &worktree);
            Body::ReleasedWorktree(released.await?)
        }
        SpaceMethod::ListWorktrees => Body::Worktrees(readable_worktrees(manager, caller).await?),
        SpaceMethod::SendReplica { asked, to, held } => {
            let sent = (manager.spaces).send_replica(&**manager, &asked, (&to, &held), caller);
            Body::SentReplica(Box::new(sent.await?))
        }
        SpaceMethod::SyncWorktree {
            worktree,
            from,
            round,
        } => {
            let manager = manager.clone();
            return Ok(Answer::connection(
                move |stream, request_id, guard| async move {
                    let round = (worktree, from, round);
                    manager
                        .spaces
                        .receive_sync_round_file(&*manager, stream, request_id, round, guard)
                        .await
                },
            ));
        }
        SpaceMethod::TakeSyncAnswer { worktree, round } => {
            let manager = manager.clone();
            return Ok(Answer::connection(
                move |stream, request_id, guard| async move {
                    let round = (worktree, round);
                    manager
                        .spaces
                        .receive_sync_answer_file(&*manager, stream, request_id, round, guard)
                        .await
                },
            ));
        }
        SpaceMethod::WorktreeChanged { worktree } => {
            manager.spaces.home_changed(&worktree);
            Body::Ok
        }
        SpaceMethod::AwaitSynced { worktree, seq } => {
            let acked = (manager.spaces).acknowledge_synced(&**manager, &worktree, seq);
            Body::SyncAcked(acked.await?)
        }
        SpaceMethod::ChangeDirectory { to } => {
            let daemon: Arc<dyn shoal_spaces::daemon::Daemon> = manager.clone();
            let changed = (manager.spaces).change_directory_for(&daemon, caller, to);
            Body::DirectoryChange(changed.await?)
        }
        SpaceMethod::EnterWorktree { worktree } => {
            let daemon: Arc<dyn shoal_spaces::daemon::Daemon> = manager.clone();
            let entered = (manager.spaces).enter_worktree(&daemon, caller, &worktree);
            Body::EnteredWorktree(Box::new(entered.await?))
        }
        SpaceMethod::IssueScope { space } => {
            Body::ScopeToken(manager.spaces.issue_scope(&space).await?)
        }
        SpaceMethod::RevokeScope { space, token } => {
            manager.spaces.revoke_scope(&space, token).await?;
            Body::Ok
        }
        SpaceMethod::SpaceEnvironment { space } => {
            Body::SpaceEnvironment(manager.spaces.space_environment(&**manager, &space).await?)
        }
        SpaceMethod::SpaceStatus { space } => {
            let mut status = manager.spaces.space_status(&**manager, &space).await?;
            status.machine = super::forwarded::answering_machine(manager, scope).await?;
            status.tokens = manager.usage.latest_turn(status.space.id()).await?;
            manager.label_status_blockers(&mut status.space).await;
            Body::SpaceStatus(Box::new(status))
        }
        SpaceMethod::SpaceSessions { space } => {
            Body::SpaceSessions(manager.spaces.space_sessions(&**manager, &space).await?)
        }
        SpaceMethod::EnterSpace { space } => {
            Body::EnteredSpace(Box::new(manager.spaces.entered_space(&space).await?))
        }
        SpaceMethod::FollowSession {
            space,
            session,
            start,
            again,
        } => {
            // Chosen first, so a space another machine has is followed there.
            let following = manager
                .spaces
                .session_to_follow(&**manager, &space, session, start)
                .await?;
            let scope = start_following(manager, (caller, scope), &space, again).await;
            let manager = manager.clone();
            return Ok(Answer::connection(
                move |stream, request_id, guard| async move {
                    manager
                        .spaces
                        .follow_session(&*manager, stream, request_id, (following, scope), guard)
                        .await
                },
            ));
        }
        SpaceMethod::FollowSessionEvents {
            space,
            session,
            start,
            again,
        } => {
            // Chosen first, so a space another machine has is followed there.
            let following = manager
                .spaces
                .events_to_follow(&**manager, &space, session, start)
                .await?;
            let scope = start_following(manager, (caller, scope), &space, again).await;
            let manager = manager.clone();
            return Ok(Answer::connection(
                move |stream, request_id, guard| async move {
                    let following = (following, scope);
                    let spaces = &manager.spaces;
                    spaces
                        .follow_session_events(&*manager, stream, request_id, following, guard)
                        .await
                },
            ));
        }
        SpaceMethod::ReadSessionPage {
            space,
            session,
            file,
            identity,
            page,
        } => {
            let read = manager.spaces.read_session_page(
                &**manager,
                &space,
                session,
                (file, identity),
                page,
            );
            Body::SessionPage(read.await?)
        }
        SpaceMethod::ReadSessionBody {
            space,
            session,
            file,
            identity,
            range,
        } => {
            let at = BodyAt {
                file,
                identity,
                range,
            };
            let body = manager
                .spaces
                .open_session_body(&**manager, &space, session, at)
                .await?;
            let manager = manager.clone();
            return Ok(Answer::connection(
                move |stream, request_id, guard| async move {
                    manager
                        .spaces
                        .stream_session_body(stream, request_id, body, guard)
                        .await
                },
            ));
        }
        SpaceMethod::ReadSessionFile {
            space,
            session,
            file,
            offset,
            length,
        } => {
            let range = offset..offset.saturating_add(length);
            let read = manager
                .spaces
                .read_session_file(&**manager, &space, session, file, range);
            Body::SessionBytes(read.await?)
        }
        SpaceMethod::AttachSession { space, viewer } => {
            let terminal = manager.open_viewer_terminal(&space, &viewer).await?;
            let manager = manager.clone();
            return Ok(Answer::connection(move |stream, request_id, guard| {
                let answer = (request_id, Body::Ok);
                let until = std::future::pending();
                manager.relay_viewer_terminal(stream, answer, terminal, until, guard)
            }));
        }
    }))
}

/// The scope token a follow of `space` checks as it goes, once it counted
/// the follow as the user's interaction with the space's agent, as
/// attaching is. A follow that follows `again` on its own is no
/// interaction. Another machine's follow is checked there as it goes, its
/// token here standing for its caller only while it starts.
async fn start_following(
    manager: &Arc<Manager>,
    (caller, scope): (&Caller, Option<&ScopeToken>),
    space: &SpaceSelector,
    again: bool,
) -> Option<ScopeToken> {
    if !again {
        let agents = &manager.agents;
        agents
            .record_user_interaction(&**manager, caller, space)
            .await;
    }
    let scope = scope.filter(|token| manager.hub.vouched_caller(token).is_none());
    scope.cloned()
}

impl Checked for SpaceMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::SetSpace { .. }
            | Self::ReparentSpace { .. }
            | Self::SetWorktreeAccess { .. }
            | Self::ReleaseWorktree { .. }
            | Self::IssueScope { .. }
            | Self::RevokeScope { .. }
            | Self::SpaceEnvironment { .. }
            | Self::SpaceSessions { .. }
            | Self::FollowSession { .. }
            | Self::FollowSessionEvents { .. }
            | Self::ReadSessionPage { .. }
            | Self::ReadSessionBody { .. }
            | Self::ReadSessionFile { .. } => Some(TargetCheck::Space),
            Self::SpaceStatus { .. } | Self::SpaceLog { .. } => Some(TargetCheck::AnySpace),
            Self::SendReplica {
                asked: AskedReplica::OfSpace(_),
                ..
            } => Some(TargetCheck::ReadyWorkspace),
            Self::AttachSession { .. } => Some(TargetCheck::SessionSpace),
            Self::EnterSpace { .. } => Some(TargetCheck::DirectorySpace),
            Self::ListSpaces { .. }
            | Self::JudgeSpaces { .. }
            | Self::ListSpacesEverywhere { .. }
            | Self::FindSpaces { .. }
            | Self::LocateSpace { .. }
            | Self::Resolve { .. }
            | Self::ResolveCurrent { .. }
            | Self::ContainingWorktree { .. }
            | Self::FindWorktree { .. }
            | Self::ListWorktrees
            | Self::SendReplica {
                asked: AskedReplica::OfWorktree { .. },
                ..
            }
            | Self::SyncWorktree { .. }
            | Self::TakeSyncAnswer { .. }
            | Self::WorktreeChanged { .. }
            | Self::AwaitSynced { .. }
            | Self::ChangeDirectory { .. }
            | Self::EnterWorktree { .. }
            | Self::WorktreeSetup { .. }
            | Self::CheckWorktreeAccess { .. }
            | Self::ResolveSet { .. }
            | Self::StatusLines { .. }
            | Self::SelectorCandidates { .. }
            | Self::SelectSpaces { .. }
            | Self::WatchSpaceEvents { .. } => None,
        }
    }
}

impl Scoped for SpaceMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            // A coordinator follows the spaces below it, removed ones too.
            SpaceMethod::SpaceLog { space, .. } => {
                manager.narrow_to_log(caller, space).await?;
                None
            }
            // It finds only the spaces the caller sees.
            SpaceMethod::ListSpaces { .. }
            | SpaceMethod::JudgeSpaces { .. }
            | SpaceMethod::ListSpacesEverywhere { .. }
            | SpaceMethod::FindSpaces { .. }
            | SpaceMethod::LocateSpace { .. }
            | SpaceMethod::SelectSpaces { .. } => None,
            // It answers only with what the caller reads.
            SpaceMethod::Resolve { .. }
            | SpaceMethod::ResolveCurrent { .. }
            | SpaceMethod::ContainingWorktree { .. }
            | SpaceMethod::FindWorktree { .. }
            | SpaceMethod::WorktreeSetup { .. }
            | SpaceMethod::CheckWorktreeAccess { .. }
            | SpaceMethod::ResolveSet { .. }
            | SpaceMethod::StatusLines { .. }
            | SpaceMethod::SelectorCandidates { .. } => None,
            // It lists only the worktrees the caller reads.
            SpaceMethod::ListWorktrees => None,
            // It moves only the caller's own space, as its agent, and enters
            // only a worktree the caller reads.
            SpaceMethod::ChangeDirectory { .. } => None,
            // It gives the caller's own space no wider access than the home
            // lets the caller give.
            SpaceMethod::EnterWorktree { .. } => None,
            // A space gets no wider access than the caller has.
            SpaceMethod::SetWorktreeAccess {
                space,
                worktree,
                access,
                hold,
            } => {
                confine_access(manager, caller, space, worktree, (*access, hold.is_some())).await?;
                Some(space)
            }
            // Both are confined there, so it names no space left to confine.
            SpaceMethod::ReparentSpace { space, parent } => {
                confine_reparent(manager, caller, space, parent).await?;
                None
            }
            // Ending an access grants nothing, so it needs only the space,
            // whatever the caller reaches of the worktree.
            SpaceMethod::ReleaseWorktree { space, .. } => Some(space),
            // A replica is a copy of what the caller reads.
            SpaceMethod::SendReplica {
                asked: AskedReplica::OfSpace(space),
                ..
            } => Some(space),
            // The home decides what access the caller may give.
            SpaceMethod::SendReplica {
                asked: AskedReplica::OfWorktree { .. },
                ..
            } => None,
            SpaceMethod::SetSpace { space, .. }
            | SpaceMethod::SpaceStatus { space }
            | SpaceMethod::EnterSpace { space }
            | SpaceMethod::SpaceSessions { space }
            | SpaceMethod::FollowSession { space, .. }
            | SpaceMethod::FollowSessionEvents { space, .. }
            | SpaceMethod::ReadSessionPage { space, .. }
            | SpaceMethod::ReadSessionBody { space, .. }
            | SpaceMethod::ReadSessionFile { space, .. } => Some(space),
            // A token for a space its scope reaches acts for no more than
            // the caller's own.
            SpaceMethod::IssueScope { space }
            | SpaceMethod::RevokeScope { space, .. }
            | SpaceMethod::SpaceEnvironment { space } => Some(space),
            // Only another machine's daemon syncs a worktree's copies.
            SpaceMethod::SyncWorktree { .. }
            | SpaceMethod::TakeSyncAnswer { .. }
            | SpaceMethod::WorktreeChanged { .. }
            | SpaceMethod::AwaitSynced { .. }
            | SpaceMethod::WatchSpaceEvents { .. } => return Err(denied()),
            // As `shoal attach` is in a scoped execution.
            SpaceMethod::AttachSession { .. } => {
                anyhow::bail!("attach to sessions outside scoped executions")
            }
        })
    }

    fn need(&self) -> Need {
        match self {
            SpaceMethod::Resolve { .. }
            | SpaceMethod::ResolveCurrent { .. }
            | SpaceMethod::ContainingWorktree { .. }
            | SpaceMethod::FindWorktree { .. }
            | SpaceMethod::ListWorktrees
            | SpaceMethod::WorktreeSetup { .. }
            | SpaceMethod::CheckWorktreeAccess { .. }
            | SpaceMethod::ResolveSet { .. }
            | SpaceMethod::StatusLines { .. }
            | SpaceMethod::SelectorCandidates { .. }
            | SpaceMethod::SpaceStatus { .. }
            | SpaceMethod::SpaceSessions { .. }
            | SpaceMethod::FollowSession { .. }
            | SpaceMethod::FollowSessionEvents { .. }
            | SpaceMethod::ReadSessionPage { .. }
            | SpaceMethod::ReadSessionBody { .. }
            | SpaceMethod::ReadSessionFile { .. }
            | SpaceMethod::SendReplica {
                asked: AskedReplica::OfSpace(_),
                ..
            } => Need::Read(Reading::Only),
            SpaceMethod::ListSpaces { .. }
            | SpaceMethod::JudgeSpaces { .. }
            | SpaceMethod::ListSpacesEverywhere { .. }
            | SpaceMethod::LocateSpace { .. }
            | SpaceMethod::SelectSpaces { .. }
            | SpaceMethod::FindSpaces { .. }
            | SpaceMethod::EnterSpace { .. }
            | SpaceMethod::SpaceLog { .. } => Need::ReadControlled(Reading::Only),
            SpaceMethod::SetSpace { .. }
            | SpaceMethod::SetWorktreeAccess { .. }
            | SpaceMethod::ReleaseWorktree { .. }
            | SpaceMethod::SendReplica {
                asked: AskedReplica::OfWorktree { .. },
                ..
            }
            | SpaceMethod::ChangeDirectory { .. }
            | SpaceMethod::EnterWorktree { .. }
            | SpaceMethod::IssueScope { .. }
            | SpaceMethod::RevokeScope { .. }
            | SpaceMethod::SpaceEnvironment { .. }
            | SpaceMethod::AttachSession { .. }
            | SpaceMethod::SyncWorktree { .. }
            | SpaceMethod::TakeSyncAnswer { .. }
            | SpaceMethod::WorktreeChanged { .. }
            | SpaceMethod::AwaitSynced { .. }
            | SpaceMethod::WatchSpaceEvents { .. } => Need::Control,
            SpaceMethod::ReparentSpace { .. } => Need::Below,
        }
    }
}

async fn readable_worktrees(
    manager: &Arc<Manager>,
    caller: &Caller,
) -> Result<Vec<ListedWorktree>> {
    let mut readable = Vec::new();
    for listed in manager.spaces.listed_worktrees() {
        let reads = (manager.coordination)
            .worktree_decision(&**manager, caller, &listed.worktree.id, Question::Read)
            .await?;
        if reads == shoal_daemon_base::callers::reach::worktrees::Decision::Yes {
            readable.push(listed);
        }
    }
    Ok(readable)
}

/// Confine a reparent of `caller` to a space below its own, which its scope
/// reaches, and a parent its scope reaches, naming both by ID. Both are
/// refused together, so that the command asks to reach both at once.
async fn confine_reparent(
    manager: &Manager,
    caller: &Caller,
    space: &mut SpaceSelector,
    parent: &mut SpaceSelector,
) -> Result<()> {
    let placed = (manager.coordination)
        .reached_parent(manager, caller, parent)
        .await;
    let moved = confine_target(manager, caller, space, Need::Below).await;
    OutsideReach::together([moved, placed])
}

pub(in crate::daemon) async fn watch_space_events(
    mut stream: UnixStream,
    request_id: u64,
    manager: Arc<Manager>,
    after: Option<EventCursor>,
    follow: bool,
    startup: OperationGuard,
) -> Result<()> {
    if after.is_some_and(|cursor| cursor.id() < 0) {
        return protocol::write(
            &mut stream,
            &Response::new(
                request_id,
                Body::error(
                    ErrorCode::InvalidRequest,
                    "event cursor must be nonnegative",
                ),
            ),
        )
        .await;
    }
    // Subscribe before the first read so a concurrent commit cannot be
    // missed: the store publishes the log's last entry after each commit
    // that appends.
    let mut changed = manager.store.watch_log();
    let end = crate::daemon::events::latest_id(&manager.store).await?;
    protocol::write(&mut stream, &Response::new(request_id, Body::Ok)).await?;
    let _finite_request = if follow {
        drop(startup);
        None
    } else {
        Some(startup)
    };
    let (mut reader, mut writer) = stream.split();
    let mut cursor = after;
    let mut pruned = None;
    loop {
        let operation = manager.gates.operation().await;
        let (items, now_pruned) =
            (crate::daemon::events::page(&manager.store, cursor, pruned, 100)).await?;
        pruned = Some(now_pruned);
        let mut delivered = false;
        for item in items {
            if let Some(id) = item.event_id() {
                if !follow && id > end {
                    break;
                }
                delivered = true;
            }
            cursor = Some(item.cursor());
            protocol::write(
                &mut writer,
                &Response::new(request_id, Body::EventItem(item)),
            )
            .await?;
        }
        // Drain the complete backlog before waiting for another commit.
        if delivered && (follow || cursor.is_some_and(|id| id < end)) {
            continue;
        }
        if !follow {
            protocol::write(&mut writer, &Response::new(request_id, Body::Ok)).await?;
            return Ok(());
        }
        drop(operation);
        let mut closed = [0u8; 1];
        tokio::select! {
            result = changed.changed() => result?,
            _ = tokio::io::AsyncReadExt::read(&mut reader, &mut closed) => return Ok(()),
        }
    }
}

#[cfg(test)]
mod tests;

/// The space a selector resolves in: `space`, else the caller's own.
pub(super) async fn resolution_context(
    manager: &Arc<Manager>,
    caller: &Caller,
    space: Option<&SpaceSelector>,
) -> Result<Option<SpaceId>> {
    Ok(match space {
        Some(space) => Some(manager.spaces.space_id_anywhere(&**manager, space).await?),
        None => Some(caller.space_id.clone()).filter(|id| !id.is_root()),
    })
}
