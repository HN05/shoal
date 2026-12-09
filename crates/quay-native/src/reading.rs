//! Reading what the right panel and the terminal drawer show of a space.
use anyhow::{Result, bail};
use shoal_client::{connection::Connector, demos, diffs, files};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    demos::{DemoUse, Running},
    diffs::{DiffDisplay, DiffOutput, decode},
    files::AttachedFile,
    space_names::SpaceSelector,
};

use crate::reason;

/// The diff of `space`'s workspace, as Git writes it without colour.
pub(crate) async fn diff(connector: &Connector, space: &SpaceId) -> Result<String, String> {
    read_diff(connector, space)
        .await
        .map_err(|error| reason(&error))
}

async fn read_diff(connector: &Connector, space: &SpaceId) -> Result<String> {
    // Quay parses the diff, so it takes a plain patch.
    let display = DiffDisplay {
        color: false,
        columns: None,
        patch: true,
    };
    let mut diff = diffs::diff(connector, SpaceSelector::from(space), display).await?;
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    loop {
        match diff.next().await? {
            DiffOutput::Stdout(data) => stdout.extend(decode(&data)?),
            DiffOutput::Stderr(data) => stderr.extend(decode(&data)?),
            DiffOutput::Exited(0) => return Ok(String::from_utf8_lossy(&stdout).into_owned()),
            DiffOutput::Exited(code) => {
                bail!(
                    "git diff exited with {code}: {}",
                    String::from_utf8_lossy(&stderr).trim()
                )
            }
        }
    }
}

pub(crate) async fn files(
    connector: &Connector,
    space: &SpaceId,
) -> Result<Vec<AttachedFile>, String> {
    (files::list(SpaceSelector::from(space))
        .send(connector)
        .await)
        .map_err(|error| reason(&error))
}

pub(crate) async fn demos(connector: &Connector, space: &SpaceId) -> Result<Vec<Running>, String> {
    (demos::running(connector, Some(SpaceSelector::from(space)), DemoUse::Watch).await)
        .map_err(|error| reason(&error))
}
