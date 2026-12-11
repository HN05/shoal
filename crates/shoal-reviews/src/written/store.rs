use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_store::{State, Write};

use super::Writer;
use crate::reviews::{ReviewId, ReviewTarget};
use crate::store::{Opener, OpenerKind};

/// Who writes as `writer`, and the space that does, space 0 for the user.
fn opener(writer: &Writer) -> (OpenerKind, SpaceId) {
    match writer {
        Writer::User => (OpenerKind::User, SpaceId::root()),
        Writer::Space(id) => (OpenerKind::Space, id.clone()),
    }
}

/// Start `writer`'s pending review of the workspace `workspace`, or find the
/// one it has.
pub fn start(
    tx: &Write<'_>,
    workspace: &SpaceId,
    writer: &Writer,
    now: UnixTime,
) -> Result<ReviewId> {
    if let Some(id) = pending_of(&tx.state(), workspace, writer) {
        return Ok(id);
    }
    let opener = match writer {
        Writer::User => Opener::User,
        Writer::Space(id) => Opener::Space(id),
    };
    let target = &ReviewTarget::Workspace;
    crate::store::insert(tx, workspace, target, &opener, (None, None), now)
}

/// `writer`'s pending review of the space `workspace`, which a thread it
/// opens towards that space joins; where it has none and `starts`, a new
/// one when the space is a workspace, since a review is of a workspace's
/// work.
pub fn joined(
    tx: &Write<'_>,
    workspace: &SpaceId,
    writer: &Writer,
    starts: bool,
) -> Result<Option<ReviewId>> {
    if let Some(id) = pending_of(&tx.state(), workspace, writer) {
        return Ok(Some(id));
    }
    if !starts || !shoal_store::spaces::is_workspace(&tx.state(), workspace) {
        return Ok(None);
    }
    start(tx, workspace, writer, UnixTime::now()).map(Some)
}

/// `writer`'s pending review of the workspace `workspace`.
pub fn pending_of(state: &State, workspace: &SpaceId, writer: &Writer) -> Option<ReviewId> {
    let (opener, id) = opener(writer);
    let written = crate::store::pending_written(state, opener, &id);
    (written.into_iter())
        .find(|(of, _)| of == workspace)
        .map(|(_, id)| id)
}

/// `writer`'s pending reviews, oldest first.
pub fn pending_by(state: &State, writer: &Writer) -> Vec<ReviewId> {
    let (opener, id) = opener(writer);
    let written = crate::store::pending_written(state, opener, &id);
    written.into_iter().map(|(_, id)| id).collect()
}

/// The pending reviews of the workspace `workspace`, whoever writes them.
pub fn pending_of_workspace(state: &State, workspace: &SpaceId) -> Vec<ReviewId> {
    crate::store::pending_of_workspace(state, workspace)
}

/// Who writes review `id`, unless a reviewer does.
pub fn writer(state: &State, id: ReviewId) -> Option<Writer> {
    match crate::store::opener(state, id)? {
        (OpenerKind::User, _) => Some(Writer::User),
        (OpenerKind::Space, id) => Some(Writer::Space(id)),
        (OpenerKind::Reviewer, _) => None,
    }
}
