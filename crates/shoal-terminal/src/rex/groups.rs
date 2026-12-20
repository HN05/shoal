//! The sessions of Shoal's dedicated server: one per space, which the
//! space's removal closes, and Home, the user's. A session is Shoal's while
//! its association file names its ID, since Rex never reuses IDs. Another
//! session under the same label is the user's.
use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;

use super::{Environment, HostName, Origin, Server};
use crate::{Destination, labelled::lock, managed_rex, sessions::Owner};

const SPACES: &str = "rex/spaces";
/// One lock for every space's association, so no lock file outlives its
/// space.
const SPACES_LOCK: &str = "rex/spaces.lock";
const HOME: &str = "rex/home";
const HOME_LABEL: &str = "Home";

/// The file that names a session's ID, and the lock that one process holds
/// while it finds or creates the session.
struct Association {
    record: PathBuf,
    lock: PathBuf,
}

impl Association {
    fn space(state: &Path, space: &SpaceId) -> Self {
        Self {
            record: state.join(SPACES).join(space.as_str()),
            lock: state.join(SPACES_LOCK),
        }
    }

    fn home(state: &Path) -> Self {
        let record = state.join(HOME);
        Self {
            lock: record.with_extension("lock"),
            record,
        }
    }

    /// The session this association names, created with `label` when it
    /// names none that runs.
    async fn session(&self, server: &Server, label: &str) -> Result<String> {
        let _lock = lock(self.lock.clone()).await?;
        if let Some(directory) = self.record.parent() {
            fs::create_dir_all(directory)?;
        }
        server.managed_session(label, &self.record).await
    }

    fn recorded(&self) -> Result<Option<String>> {
        match fs::read_to_string(&self.record) {
            Ok(session) => Ok(Some(session)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
}

impl crate::Dedicated for super::Rex {
    fn state<'a>(&self, origin: &'a Origin) -> Option<&'a Path> {
        Server::managed_state(&origin.data)
    }

    fn open_home_shell<'a>(
        &'a self,
        state: &'a Path,
        shell: crate::HomeShell<'a>,
        env: &'a Environment,
        http: &'a shoal_http::LazyClient,
    ) -> futures_util::future::BoxFuture<'a, Result<crate::OpenedShell>> {
        Box::pin(async move {
            let endpoint = managed_rex::connect(state, http.get()?, env).await?;
            super::home::open_shell(state, &Server::managed(endpoint)?, shell).await
        })
    }

    /// The space's session, or the place beside which a start opens when
    /// that place is in the session.
    fn connect<'a>(
        &'a self,
        state: &'a Path,
        destination: Destination<'a>,
        env: &'a Environment,
        http: &'a shoal_http::LazyClient,
    ) -> futures_util::future::BoxFuture<'a, Result<Origin>> {
        Box::pin(async move {
            let endpoint = managed_rex::connect(state, http.get()?, env).await?;
            opening_place(state, &Server::managed(endpoint)?, destination).await
        })
    }
}

/// Where `destination`'s start opens on `server`, the dedicated server of
/// `state`.
async fn opening_place(
    state: &Path,
    server: &Server,
    destination: Destination<'_>,
) -> Result<Origin> {
    let space = destination.space;
    let session = Association::space(state, space.id)
        .session(server, space.name)
        .await?;
    let near = destination
        .near
        .filter(|near| Server::managed_state(&near.data) == Some(state));
    if let Some(near) = near
        && in_session(server, near, &session).await?
    {
        return Ok(Origin {
            data: server.data(),
            ..near.clone()
        });
    }
    Ok(group(server, session))
}

async fn in_session(server: &Server, place: &Origin, session: &str) -> Result<bool> {
    Ok(match &place.place {
        Some(block) => (server.block(block).await?).is_some_and(|block| block.session == session),
        None => place.group.as_deref() == Some(session),
    })
}

pub(super) fn group(server: &Server, session: String) -> Origin {
    Origin {
        host: HostName::Rex,
        group: Some(session),
        place: None,
        data: server.data(),
        owned: false,
        instance: None,
        nested: None,
    }
}

/// Home, the user's session on the dedicated server of `state`.
pub(super) async fn home_session(state: &Path, server: &Server) -> Result<String> {
    Association::home(state).session(server, HOME_LABEL).await
}

/// The sessions the associations on the dedicated server of `state` name,
/// by their IDs, with their spaces, while the server runs. A session that
/// ended counts too, so its space's removal deletes the association.
pub(crate) async fn space_sessions(state: &Path) -> Result<Vec<crate::sessions::Session>> {
    let associated = associated(state)?;
    if associated.is_empty() || managed_rex::running(state).await?.is_none() {
        return Ok(Vec::new());
    }
    Ok(associated
        .into_iter()
        .map(|(space, name)| crate::sessions::Session { name, space })
        .collect())
}

/// Each space with an association, and the session it names.
pub(super) fn associated(state: &Path) -> Result<Vec<(SpaceId, String)>> {
    let directory = state.join(SPACES);
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut associated = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let Some(space) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        // A record that is still being written.
        if space.starts_with('.') {
            continue;
        }
        let space = SpaceId::from(space.to_owned());
        if let Some(session) = Association::space(state, &space).recorded()? {
            associated.push((space, session));
        }
    }
    Ok(associated)
}

/// The session the association of the space `id` names, if any.
pub(super) fn space_association(state: &Path, id: &SpaceId) -> Result<Option<String>> {
    Association::space(state, id).recorded()
}

/// Close `session`, `owner`'s session on the dedicated server of `state`.
/// The windows still in it hold the user's terminals or other spaces'
/// blocks, which the user moved there, so they move to Home first. A
/// session another association names, or none, is not `owner`'s, and a
/// stopped server keeps the association for a later sweep.
pub(crate) async fn close_space_session(state: &Path, session: &str, owner: &Owner) -> Result<()> {
    let Owner::Space(space) = owner else {
        bail!("Rex session {session} belongs to no demo");
    };
    let association = Association::space(state, space);
    let _lock = lock(association.lock.clone()).await?;
    if association.recorded()?.as_deref() != Some(session) {
        return Ok(());
    }
    let Some(endpoint) = managed_rex::running(state).await? else {
        return Ok(());
    };
    let server = Server::managed(endpoint)?;
    if let Some(windows) = server.window_ids(session).await? {
        if !windows.is_empty() {
            let home = home_session(state, &server).await?;
            for window in &windows {
                server.transfer_window(session, window, &home).await?;
            }
        }
        server.destroy_session(session).await?;
    }
    fs::remove_file(&association.record)?;
    Ok(())
}

#[cfg(test)]
mod tests;
