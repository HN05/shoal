//! Which demo a start runs: the command it gives, else the configured demo
//! it names or the only one configured, with what the start replaces of its
//! definition.
use std::collections::BTreeMap;

use anyhow::{Context as _, Result, bail};
use shoal_protocol::demos::{Demo, Overrides, Start, validate_name};

/// The name of a demo whose command a start gives without one.
const DEFAULT_NAME: &str = "demo";

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Chosen {
    pub name: String,
    pub demo: Demo,
    pub command: Vec<String>,
}

/// The demo `start` runs among those `configured`, checked whole.
pub(crate) fn chosen(configured: &BTreeMap<String, Demo>, start: &Start) -> Result<Chosen> {
    start.overrides.validate()?;
    let chosen = choose(configured, start.name.clone(), start.command.clone())?;
    let chosen = chosen.with(start.overrides.clone());
    chosen.demo.validate_scheme()?;
    chosen.demo.validate_viewer()?;
    Ok(chosen)
}

fn choose(
    configured: &BTreeMap<String, Demo>,
    name: Option<String>,
    command: Vec<String>,
) -> Result<Chosen> {
    if !command.is_empty() {
        let name = name.unwrap_or_else(|| DEFAULT_NAME.to_owned());
        validate_name(&name)?;
        let demo = configured.get(&name).cloned().unwrap_or_else(|| Demo {
            cmd: Vec::new(),
            preset: None,
            open: None,
            scheme: None,
            viewer: None,
            ports: None,
        });
        return Ok(Chosen {
            name,
            demo,
            command,
        });
    }
    let names = || configured.keys().cloned().collect::<Vec<_>>().join(", ");
    let (name, demo) = match name {
        Some(name) => {
            let demo = configured.get(&name).with_context(|| {
                if configured.is_empty() {
                    format!("no demo named {name} is configured; pass its command after --")
                } else {
                    format!(
                        "no demo named {name} is configured; configured demos: {}",
                        names()
                    )
                }
            })?;
            (name, demo.clone())
        }
        None => {
            let mut demos = configured.iter();
            match (demos.next(), demos.next()) {
                (Some((name, demo)), None) => (name.clone(), demo.clone()),
                (None, _) => bail!("no demo is configured; pass a command after --"),
                (Some(_), Some(_)) => bail!("name the demo to start: {}", names()),
            }
        }
    };
    let command = demo.cmd.clone();
    Ok(Chosen {
        name,
        demo,
        command,
    })
}

impl Chosen {
    fn with(mut self, overrides: Overrides) -> Self {
        if overrides.preset.is_some() {
            self.demo.preset = overrides.preset;
        }
        if overrides.scheme.is_some() {
            self.demo.scheme = overrides.scheme;
        }
        if let Some(open) = overrides.open {
            self.demo.open = Some(vec!["sh".into(), "-c".into(), open]);
        }
        if !overrides.ports.is_empty() {
            self.demo.ports = Some(overrides.ports);
        }
        self
    }

    /// The ports the demo reserves: those configured, else one named after
    /// the demo for a preset that serves.
    pub(crate) fn port_names(&self) -> Vec<String> {
        match (&self.demo.ports, self.demo.preset) {
            (Some(ports), _) => ports.clone(),
            (None, Some(preset)) if preset.serves() => vec![self.name.clone()],
            (None, _) => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests;
