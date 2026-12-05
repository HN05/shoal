//! The records spaces coordinate through: approval requests, threads and
//! the actions their posts answer, edits, reviews, linked issues,
//! attached files, and blockers and what new ones name.
use anyhow::Result;
use clap_complete::engine::CompletionCandidate;

use super::super::decorate::Target;
use crate::client::connection::CommandPaths;
use crate::model::{QueueEntry, Spaces};
use crate::state::QueueKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::DecisionStatus;
use shoal_protocol::edits::Edit;
use shoal_protocol::files::AttachedFile;
use shoal_protocol::model::SpaceLinks;
use shoal_protocol::progress::{Progress, RecordedBlocker};
use shoal_protocol::protocol::EditFilter;
use shoal_protocol::reviews::Review;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::surfaces::Surface;
use shoal_protocol::threads::{ThreadNumber, ThreadState};

/// The pending approval requests the caller reads.
pub(super) async fn approval_requests(paths: &CommandPaths) -> Result<Vec<CompletionCandidate>> {
    let requests = crate::client::approvals::list(paths, None).await?;
    Ok(requests
        .iter()
        .filter(|r| r.status == DecisionStatus::Pending)
        .map(|r| {
            CompletionCandidate::new(r.number.to_string())
                .help(Some(crate::cli::commands::approval_summary(r).into()))
        })
        .collect())
}

/// The open threads the caller takes part in.
pub(super) async fn threads(paths: &CommandPaths) -> Result<Vec<CompletionCandidate>> {
    let threads = crate::client::threads::list(paths, None, ThreadState::Open)
        .await?
        .threads;
    Ok(threads
        .iter()
        .map(|thread| {
            CompletionCandidate::new(thread.number.to_string())
                .help(Some(crate::cli::commands::thread_summary(thread).into()))
        })
        .collect())
}

/// The actions a post in `thread` answers, posted as the space `from`
/// when the caller carries no token, as `send` posts.
pub(super) async fn surface_actions(
    paths: &CommandPaths,
    thread: ThreadNumber,
    from: Option<SpaceSelector>,
) -> Result<Vec<CompletionCandidate>> {
    let offer = crate::client::threads::answered_offer(paths, thread, from).await?;
    let surface = offer.as_ref().and_then(|post| post.post.ui.as_ref());
    Ok(surface.map_or_else(Vec::new, surface_action_candidates))
}

/// Each action of `surface` by its id, described by its button's label.
pub(in crate::cli::completion) fn surface_action_candidates(
    surface: &Surface,
) -> Vec<CompletionCandidate> {
    (surface.actions().into_iter())
        .map(|action| CompletionCandidate::new(action.id).help(Some(action.label.into())))
        .collect()
}

/// The edits in `space`, else in the caller's own.
pub(super) async fn edits(
    paths: &CommandPaths,
    space: Option<SpaceSelector>,
) -> Result<Vec<CompletionCandidate>> {
    let filter = EditFilter {
        space,
        thread: None,
        since: None,
    };
    let edits = crate::client::edits::list(paths, filter).await?;
    Ok(edit_candidates(&edits))
}

/// Each edit by its number, described by who made it and where.
pub(in crate::cli::completion) fn edit_candidates(edits: &[Edit]) -> Vec<CompletionCandidate> {
    (edits.iter())
        .map(|edit| {
            let help = format!("{} {}", edit.author, edit.place());
            CompletionCandidate::new(edit.number.to_string()).help(Some(help.into()))
        })
        .collect()
}

/// The reviews the caller reads that have yet to end.
pub(super) async fn reviews(paths: &CommandPaths) -> Result<Vec<CompletionCandidate>> {
    let reviews = crate::client::reviews::list(None, None).send(paths).await?;
    Ok(review_candidates(&reviews))
}

/// Each active review by its ID, described by its workspace and state.
pub(in crate::cli::completion) fn review_candidates(
    reviews: &[Review],
) -> Vec<CompletionCandidate> {
    (reviews.iter())
        .filter(|review| review.state.is_active())
        .map(|review| {
            let help = format!("{} ({})", review.workspace, review.state);
            CompletionCandidate::new(review.id.to_string()).help(Some(help.into()))
        })
        .collect()
}

/// Each issue `links` names, whatever its relation, by its number,
/// described by its title when known.
pub(in crate::cli::completion) fn linked_issue_candidates(
    links: &SpaceLinks,
) -> Vec<CompletionCandidate> {
    let linked = [&links.issues, &links.opened, &links.related].into_iter();
    (linked.flatten())
        .filter_map(|item| {
            let number = item.url.issue().ok()?;
            let help = item
                .title
                .clone()
                .unwrap_or_else(|| item.url.url().to_owned());
            Some(CompletionCandidate::new(number.to_string()).help(Some(help.into())))
        })
        .collect()
}

/// The files attached to `space`, by name or, for
/// [`Target::AttachedFileIds`], by record number.
pub(super) async fn attached_files(
    paths: &CommandPaths,
    space: SpaceSelector,
    target: Target,
) -> Result<Vec<CompletionCandidate>> {
    let files = crate::client::files::list(space).send(paths).await?;
    Ok(match target {
        Target::AttachedFileIds => attached_file_id_candidates(&files),
        _ => attached_file_candidates(&files),
    })
}

/// Each attached file by its name, described by its title when it has one.
pub(in crate::cli::completion) fn attached_file_candidates(
    files: &[AttachedFile],
) -> Vec<CompletionCandidate> {
    (files.iter())
        .map(|file| {
            CompletionCandidate::new(file.name.clone()).help(file.title.clone().map(Into::into))
        })
        .collect()
}

/// Each attached file by its record number, described by its title, else
/// its name.
pub(in crate::cli::completion) fn attached_file_id_candidates(
    files: &[AttachedFile],
) -> Vec<CompletionCandidate> {
    (files.iter())
        .map(|file| {
            let help = file.title.clone().unwrap_or_else(|| file.name.clone());
            CompletionCandidate::new(file.id.to_string()).help(Some(help.into()))
        })
        .collect()
}

/// What a launch may wait for that Shoal records: the spaces and queued
/// launches. The daemon decides the launch's repository, and refuses one
/// of another; an issue comes from the forge, which completion does not
/// ask.
pub(super) async fn blocking_work(
    paths: &CommandPaths,
    spaces: &Spaces,
) -> Result<Vec<CompletionCandidate>> {
    let entries = crate::client::queue::entries(paths).await?;
    let mut candidates = blocking_space_candidates(spaces, None);
    candidates.extend(queued_agent_candidates(&entries));
    Ok(candidates)
}

/// Each space but `blocked`, which cannot block itself, by its ID, which
/// a blocker takes, described by its number and name.
pub(in crate::cli::completion) fn blocking_space_candidates(
    spaces: &Spaces,
    blocked: Option<&SpaceId>,
) -> Vec<CompletionCandidate> {
    (spaces.iter())
        .filter(|space| Some(&space.id) != blocked)
        .map(|space| {
            let help = format!("{} {}", space.number, space.name);
            CompletionCandidate::new(space.id.to_string()).help(Some(help.into()))
        })
        .collect()
}

/// Each queued launch by its ID, which a blocker takes, described by its
/// name and state. A restore's space completes as a space instead.
pub(in crate::cli::completion) fn queued_agent_candidates(
    entries: &[QueueEntry],
) -> Vec<CompletionCandidate> {
    (entries.iter())
        .filter(|entry| entry.kind == QueueKind::Launch)
        .map(|entry| {
            let help = format!("{} ({})", entry.name, entry.state);
            CompletionCandidate::new(entry.id.to_string()).help(Some(help.into()))
        })
        .collect()
}

/// The blockers of `space` itself, or of its step `step`.
pub(super) async fn blockers(
    paths: &CommandPaths,
    space: SpaceSelector,
    step: Option<usize>,
) -> Result<Vec<CompletionCandidate>> {
    let progress = crate::client::progress::get(space).send(paths).await?;
    let blockers = progress
        .as_ref()
        .map_or(&[][..], |progress| blockers_of(progress, step));
    Ok(blocker_candidates(blockers))
}

/// The blockers of the space `progress` reports, or of its step `step`,
/// numbered from 1 as `shoal progress` shows them.
pub(in crate::cli::completion) fn blockers_of(
    progress: &Progress,
    step: Option<usize>,
) -> &[RecordedBlocker] {
    match step {
        None => &progress.blockers,
        Some(step) => (step.checked_sub(1))
            .and_then(|index| progress.steps.get(index))
            .map_or(&[], |step| &step.blockers),
    }
}

/// Each blocker by the space ID or URL that selects it, described by its
/// name and why it blocks.
pub(in crate::cli::completion) fn blocker_candidates(
    blockers: &[RecordedBlocker],
) -> Vec<CompletionCandidate> {
    (blockers.iter())
        .map(|blocker| {
            let help = format!("{}: {}", blocker.name, blocker.reason);
            CompletionCandidate::new(blocker.target.clone()).help(Some(help.into()))
        })
        .collect()
}
