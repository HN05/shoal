//! The daemon's worker that places a demo it starts, through a terminal
//! host where the terminal that asked for it would.
use std::ffi::OsString;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::Unplaced;
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    client::{connection::CommandPaths, demos},
    hosting::{self, Caller},
    protocol::ConfigTarget,
    sessions::Origin,
    workers::{Worker, internal_command},
};

/// Place `demo` of `workspace`, running `command`, telling the daemon why
/// when that fails.
pub async fn place(
    paths: &CommandPaths,
    workspace: SpaceId,
    demo: Unplaced,
    command: Vec<OsString>,
) -> Result<i32> {
    let placed = start(paths, &workspace, &demo, &command).await;
    if let Err(error) = &placed {
        let workspace = SpaceSelector::id(&workspace);
        let failed = demos::fail_start(paths, workspace, demo.id, format!("{error:#}")).await;
        if let Err(error) = failed {
            eprintln!("warning: cannot tell the daemon the demo did not start: {error:#}");
        }
    }
    placed.map(|()| 0)
}

/// Start `demo`'s wrapper in the place a host opens for it, near the place
/// the start came from.
async fn start(
    paths: &CommandPaths,
    workspace: &SpaceId,
    demo: &Unplaced,
    command: &[OsString],
) -> Result<()> {
    let selector = SpaceSelector::id(workspace);
    let workspace = (crate::client::workspaces::inspect(selector.clone()))
        .send(paths)
        .await?
        .workspace;
    let settings = crate::settings::of(paths, ConfigTarget::Space(selector)).await?;
    let origin = crate::terminal::queued::queued_origin()?;
    let worker = |place: &Origin| {
        let launch = serde_json::to_string(&demo.clone().placed(place.clone()))?;
        internal_command(
            paths,
            false,
            Worker::Demo {
                workspace: &workspace.id,
                launch: &launch,
                command,
            },
        )
    };
    let caller = Caller {
        paths,
        json: false,
        place: None,
    };
    let host = hosting::start_demo(
        caller,
        &settings,
        &workspace,
        origin.as_ref(),
        &demo.name,
        &demo.id,
        &worker,
    );
    let place = host.await?;
    // The demo is placed: a failure to report its place, as when an update
    // changed the protocol, must not hand the worker over to place it again.
    let workspace = SpaceSelector::id(&workspace.id);
    if let Err(error) = demos::record_place(paths, workspace, demo.id.clone(), place).await {
        eprintln!("warning: cannot tell the daemon where the demo runs: {error:#}");
    }
    Ok(())
}
