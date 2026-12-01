//! How a demo's preset shows it.
use anyhow::{Context as _, Result};

use crate::client::connection::CommandPaths;
use shoal_protocol::demos::{Launch, Preset, Running, SIM_UDID};

/// Show the demo as its preset does. Over SSH nothing on this machine's
/// screen reaches the user, so the preset says how to reach the demo
/// instead, through a simulator demo's viewer.
pub(super) async fn open(paths: &CommandPaths, preset: Preset, demo: &Running) -> Result<()> {
    let ssh = std::env::var("SSH_CONNECTION").ok();
    let viewer = match preset {
        Preset::Simulator if ssh.is_some() && demo.launch.viewer_command.is_some() => {
            Some(crate::demos::start_viewer(paths, demo).await?.1)
        }
        _ => None,
    };
    for line in instructions(preset, &demo.launch, ssh.as_deref(), viewer)? {
        outln!("{line}");
    }
    if preset == Preset::Simulator && ssh.is_none() {
        show_simulator(&demo.launch)?;
    }
    Ok(())
}

fn show_simulator(launch: &Launch) -> Result<()> {
    let udid = launch
        .environment
        .get(SIM_UDID)
        .with_context(|| format!("demo {} has no simulator", launch.name))?;
    std::process::Command::new("open")
        .args(["-a", "Simulator", "--args", "-CurrentDeviceUDID", udid])
        .status()
        .context("open Simulator")?;
    Ok(())
}

fn instructions(
    preset: Preset,
    launch: &Launch,
    ssh: Option<&str>,
    viewer: Option<u16>,
) -> Result<Vec<String>> {
    let host = ssh.and_then(|connection| connection.split_whitespace().nth(2));
    Ok(match preset {
        Preset::Server | Preset::Web => {
            let (Some(port), Some(location)) = (launch.port(), launch.location()) else {
                anyhow::bail!("demo {} has no port", launch.name);
            };
            reach(location, port, host)
        }
        Preset::Simulator => {
            let udid = launch
                .environment
                .get(SIM_UDID)
                .with_context(|| format!("demo {} has no simulator", launch.name))?;
            let url = launch.viewer(viewer).and_then(|viewer| viewer.url);
            match (host, viewer.zip(url)) {
                (Some(host), Some((port, url))) => reach(url, port, Some(host)),
                (Some(_), None) => vec![format!(
                    "Demo {} runs on simulator {udid}, whose viewer is off",
                    launch.name
                )],
                (None, _) => vec![format!("Opening simulator {udid}")],
            }
        }
    })
}

fn reach(location: String, port: u16, host: Option<&str>) -> Vec<String> {
    let mut lines = vec![location];
    if let Some(host) = host {
        let user = std::env::var("USER").unwrap_or_default();
        lines.push(format!(
            "Forward the port first: ssh -L {port}:localhost:{port} {user}@{host}"
        ));
    }
    lines
}

#[cfg(test)]
mod tests;
