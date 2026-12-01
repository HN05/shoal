//! `shoal demo` for a `server`, `web` or `simulator` demo another joined
//! machine runs, which `shoal-client` forwards to a loopback port here.
use anyhow::Result;
use shoal_protocol::demos::Running;

use crate::{
    cli::{args::sessions::DemoArgs, context::CommandContext},
    client::output::demo::Forwarding,
    demos,
};

pub(super) async fn forward(
    ctx: &CommandContext<DemoArgs>,
    demo: Running,
    machine: &str,
) -> Result<i32> {
    let forward = demos::forward(ctx.paths.clone(), demo).await?;
    let forwarding = Forwarding {
        name: forward.demo.launch.name.clone(),
        machine: machine.to_owned(),
        location: forward.location.clone(),
        port: forward.port,
    };
    ctx.show(forwarding, |forwarding| {
        outln!("{}", forwarding.location);
        eprintln!(
            "Forwarding demo {} of machine {}; Ctrl-C stops",
            forwarding.name, forwarding.machine
        );
    })?;
    let name = forward.demo.launch.name.clone();
    let warn = |error: anyhow::Error| {
        eprintln!("warning: a connection to demo {name} failed: {error:#}");
    };
    tokio::select! {
        served = forward.serve(warn) => served?,
        signal = tokio::signal::ctrl_c() => signal?,
    }
    Ok(0)
}
