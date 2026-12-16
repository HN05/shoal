use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_store::{State, Write};

use super::Writer;
use crate::reviews::{ReviewId, ReviewTarget};
use crate::store::{Opener, OpenerKind};

fn opener(writer: &Writer) -> (OpenerKind, SpaceId) {
    match writer {
        Writer::User => (OpenerKind::User, SpaceId::root()),
        Writer::Space(id) => (OpenerKind::Space, id.clone()),
    }
}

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

pub fn pending_of(state: &State, workspace: &SpaceId, writer: &Writer) -> Option<ReviewId> {
    let (opener, id) = opener(writer);
    let written = crate::store::pending_written(state, opener, &id);
    (written.into_iter())
        .find(|(of, _)| of == workspace)
        .map(|(_, id)| id)
}

pub fn pending_by(state: &State, writer: &Writer) -> Vec<ReviewId> {
    let (opener, id) = opener(writer);
    let written = crate::store::pending_written(state, opener, &id);
    written.into_iter().map(|(_, id)| id).collect()
}

pub fn pending_of_workspace(state: &State, workspace: &SpaceId) -> Vec<ReviewId> {
    crate::store::pending_of_workspace(state, workspace)
}

pub fn writer(state: &State, id: ReviewId) -> Option<Writer> {
    match crate::store::opener(state, id)? {
        (OpenerKind::User, _) => Some(Writer::User),
        (OpenerKind::Space, id) => Some(Writer::Space(id)),
        (OpenerKind::Reviewer | OpenerKind::Forge, _) => None,
    }
}
