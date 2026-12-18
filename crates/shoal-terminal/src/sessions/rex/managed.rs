use super::{Created, Rex, SERVER, program};
use crate::managed_rex::Endpoint;
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

impl Rex {
    pub(crate) fn managed(endpoint: Endpoint) -> Result<Self> {
        Ok(Self {
            program: endpoint.binary,
            server: Some(
                endpoint
                    .socket
                    .into_os_string()
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("invalid Rex socket path"))?,
            ),
        })
    }

    pub(crate) fn managed_state(data: &BTreeMap<String, String>) -> Option<&Path> {
        managed_socket(data.get(SERVER)?)?.parent()?.parent()
    }

    pub(super) fn resolve(server: Option<&str>, directory: Option<PathBuf>) -> Result<Self> {
        if let Some(socket) = server.and_then(managed_socket) {
            let directory = directory.context("missing dedicated Rex binary directory")?;
            let root = socket.parent().unwrap();
            let binary = directory.join("rex");
            let releases = crate::managed_rex::release_dir(&binary)?.parent();
            ensure!(
                releases.is_some_and(|releases| same_directory(releases, &root.join("releases"))),
                "invalid dedicated Rex binary directory"
            );
            return Self::managed(Endpoint {
                binary,
                socket: socket.to_owned(),
            });
        }
        Ok(Self {
            program: program(directory)?,
            server: server.map(str::to_owned),
        })
    }

    /// The socket of Shoal's own server, when this is it.
    pub(crate) fn managed_socket(&self) -> Option<&Path> {
        managed_socket(self.server.as_deref()?)
    }

    pub(super) fn managed_root(&self) -> Option<&Path> {
        self.managed_socket()?.parent()
    }

    pub(crate) async fn managed_session(&self, label: &str, association: &Path) -> Result<String> {
        match fs::read_to_string(association) {
            Ok(id) => {
                if self
                    .sessions()
                    .await?
                    .iter()
                    .any(|session| session.session_id == id)
                {
                    return Ok(id);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let mut record = tempfile::NamedTempFile::new_in(association.parent().unwrap())?;
        let output = self.call("session.create", json!({"label":label})).await?;
        let created: Created = serde_json::from_slice(&output).context("invalid Rex session")?;
        record.write_all(created.session_id.as_bytes())?;
        record.persist(association)?;
        Ok(created.session_id)
    }
}

fn managed_socket(server: &str) -> Option<&Path> {
    let socket = Path::new(server.strip_prefix("unix://").unwrap_or(server));
    (socket.is_absolute() && socket.ends_with("rex/control")).then_some(socket)
}

/// Rex resolves symlinks in the binary directory it gives a block, such as
/// `/tmp` to `/private/tmp` on macOS, but keeps the socket path it was given.
fn same_directory(first: &Path, second: &Path) -> bool {
    first == second
        || matches!(
            (fs::canonicalize(first), fs::canonicalize(second)),
            (Ok(first), Ok(second)) if first == second
        )
}
