//! A block of the dedicated server that the server restores as it starts,
//! where the agent that ran there may resume Shoal.
use std::path::Path;

use anyhow::Result;

use super::Server;
use crate::{
    env::Environment,
    managed_rex,
    sessions::{HostName, Origin},
};

/// Start the stopped dedicated server of `state` that held `place`, which
/// restores its sessions as it starts. Returns whether `place` came back
/// with them; false for a place of another server, for one whose agent ran
/// in a nested session, which reported nothing for Rex to resume, or while
/// the server runs, since it then restores nothing.
pub async fn restore_place(
    state: &Path,
    place: &Origin,
    env: &Environment,
    http: &shoal_http::LazyClient,
) -> Result<bool> {
    let ours = place.host == HostName::Rex
        && place.nested.is_none()
        && Server::managed_state(&place.data) == Some(state);
    let Some(block) = place.place.as_deref().filter(|_| ours) else {
        return Ok(false);
    };
    if managed_rex::running(state).await?.is_some() {
        return Ok(false);
    }
    let endpoint = managed_rex::connect(state, http.get()?, env).await?;
    Ok(Server::managed(endpoint)?.block(block).await?.is_some())
}
