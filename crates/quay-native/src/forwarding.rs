//! Forwarding another machine's demo to a port of this one while the core
//! keeps it, through `shoal-client`.
use anyhow::{Context as _, Result};
use quay_core::Msg;
use shoal_client::{
    connection::Connector,
    demos::{self, Forward},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::DemoUse;
use shoal_protocol::space_names::SpaceSelector;
use tokio::sync::mpsc;

use crate::reason;

/// Forward `space`'s demo `name` until the task is aborted, reporting
/// where it serves, or why it failed, as `Msg::DemoForwarded`.
pub(crate) async fn run(
    connector: Connector,
    space: SpaceId,
    name: String,
    messages: mpsc::UnboundedSender<Msg>,
) {
    let report = |result: Result<String, String>| {
        let _ = messages.send(Msg::DemoForwarded {
            space: space.clone(),
            name: name.clone(),
            result,
        });
    };
    let forward = match start(connector, &space, &name).await {
        Ok(forward) => forward,
        Err(error) => return report(Err(reason(&error))),
    };
    report(Ok(forward.location.clone()));
    // A connection that fails shows in the page or tool that made it.
    if let Err(error) = forward.serve(|_| {}).await {
        report(Err(reason(&error)));
    }
}

async fn start(connector: Connector, space: &SpaceId, name: &str) -> Result<Forward<Connector>> {
    let listed = demos::running(
        &connector,
        Some(SpaceSelector::from(space)),
        DemoUse::Operate,
    )
    .await?;
    let demo = (listed.into_iter())
        .find(|demo| demo.launch.name == name)
        .with_context(|| format!("demo {name} no longer runs"))?;
    demos::forward(connector, demo).await
}
