//! How a demo's preset shows it.
use anyhow::{Context as _, Result};

use crate::{client::connection::CommandPaths, env::Environment};
use shoal_protocol::demos::{Launch, Preset, Running, SIM_UDID};

/// Show the demo as its preset does. Over SSH nothing on this machine's
/// screen reaches the user, so the preset says how to reach the demo
/// instead, through a simulator demo's viewer.
pub(super) async fn open(
    (paths, env): (&CommandPaths, &Environment),
    preset: Preset,
    demo: &Running,
) -> Result<()> {
    let ssh = Ssh::of(env);
    let viewer = match preset {
        Preset::Simulator if ssh.is_some() && demo.launch.viewer_command.is_some() => {
            Some(crate::demos::start_viewer(paths, demo).await?.1)
        }
        _ => None,
    };
    for line in instructions(preset, &demo.launch, ssh, viewer)? {
        outln!("{line}");
    }
    if preset == Preset::Simulator && ssh.is_none() {
        show_simulator(&demo.launch)?;
    }
    Ok(())
}

/// The SSH session this command runs in: its connection, as
/// `SSH_CONNECTION` gives it, and the user it logged in as.
#[derive(Clone, Copy)]
struct Ssh<'a> {
    connection: &'a str,
    user: &'a str,
}

impl<'a> Ssh<'a> {
    /// The session `env`, the environment this process inherited, names.
    fn of(env: &'a Environment) -> Option<Self> {
        Some(Self {
            connection: env.var("SSH_CONNECTION")?,
            user: env.var("USER").unwrap_or_default(),
        })
    }

    /// The user and the host they connected to.
    fn login(self) -> Option<(&'a str, &'a str)> {
        let host = self.connection.split_whitespace().nth(2)?;
        Some((self.user, host))
    }
}

fn show_simulator(launch: &Launch) -> Result<()> {
    let udid = launch
        .environment
        .get(SIM_UDID)
        .with_context(|| format!("demo {} has no simulator", launch.name))?;
    let mut open = std::process::Command::new("open");
    crate::env::hand_down(&mut open);
    open.args(["-a", "Simulator", "--args", "-CurrentDeviceUDID", udid])
        .status()
        .context("open Simulator")?;
    Ok(())
}

fn instructions(
    preset: Preset,
    launch: &Launch,
    ssh: Option<Ssh<'_>>,
    viewer: Option<u16>,
) -> Result<Vec<String>> {
    let login = ssh.and_then(Ssh::login);
    Ok(match preset {
        Preset::Server | Preset::Web => {
            let (Some(port), Some(location)) = (launch.port(), launch.location()) else {
                anyhow::bail!("demo {} has no port", launch.name);
            };
            reach(location, port, login)
        }
        Preset::Simulator => {
            let udid = launch
                .environment
                .get(SIM_UDID)
                .with_context(|| format!("demo {} has no simulator", launch.name))?;
            let url = launch.viewer(viewer).and_then(|viewer| viewer.url);
            match (login, viewer.zip(url)) {
                (Some(login), Some((port, url))) => reach(url, port, Some(login)),
                (Some(_), None) => vec![format!(
                    "Demo {} runs on simulator {udid}, whose viewer is off",
                    launch.name
                )],
                (None, _) => vec![format!("Opening simulator {udid}")],
            }
        }
    })
}

fn reach(location: String, port: u16, login: Option<(&str, &str)>) -> Vec<String> {
    let mut lines = vec![location];
    if let Some((user, host)) = login {
        lines.push(format!(
            "Forward the port first: ssh -L {port}:localhost:{port} {user}@{host}"
        ));
    }
    lines
}

#[cfg(test)]
mod tests;
