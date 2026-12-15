use crate::space_names::SpaceName;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use std::collections::BTreeMap;

use anyhow::{Context, Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

pub const PORT: &str = "PORT";
pub const SIM_UDID: &str = "SHOAL_SIM_UDID";
/// What shows a simulator demo's device unless its `viewer` says otherwise:
/// serve-sim's preview, which streams the device over HTTP and takes input
/// over a WebSocket on the one port.
pub const DEFAULT_VIEWER: &[&str] = &["serve-sim", "--port", "{port}", "{udid}"];

states!(
    Preset: ValueEnum {
        Server => "server",
        Web => "web",
        Simulator => "simulator",
    }
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DemoUse {
    Watch,
    Operate,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Screen {
    pub name: String,
    pub screen: String,
}

states!(
    Scheme: ValueEnum {
        Http => "http",
        Https => "https",
    }
);

states!(
    Kind {
        Terminal => "terminal",
        Server => "server",
        Web => "web",
        Simulator => "simulator",
    }
);

impl Preset {
    pub fn serves(self) -> bool {
        matches!(self, Self::Server | Self::Web)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Demo {
    pub cmd: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<Preset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheme: Option<Scheme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer: Option<ViewerSetting>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum ViewerSetting {
    Enabled(bool),
    Command(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Launch {
    /// Unique to one start, so the starting CLI finds its own record.
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<Preset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheme: Option<Scheme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer_command: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub environment: BTreeMap<String, String>,
    #[serde(flatten)]
    pub origin: crate::sessions::Origin,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Running {
    pub workspace_id: SpaceId,
    pub workspace: SpaceName,
    pub execution_id: ExecutionId,
    pub started_at: crate::time::UnixTime,
    pub has_run: bool,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer: Option<Viewer>,
    #[serde(flatten)]
    pub launch: Launch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<crate::hub::Machine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Viewer {
    pub tool: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

impl Launch {
    pub fn kind(&self) -> Kind {
        match self.preset {
            None => Kind::Terminal,
            Some(Preset::Server) => Kind::Server,
            Some(Preset::Web) => Kind::Web,
            Some(Preset::Simulator) => Kind::Simulator,
        }
    }

    pub fn port(&self) -> Option<u16> {
        self.environment.get(PORT)?.parse().ok()
    }

    pub fn address(&self) -> Option<String> {
        let port = self.environment.get(PORT)?;
        Some(format!("localhost:{port}"))
    }

    pub fn url(&self) -> Option<String> {
        if self.preset != Some(Preset::Web) {
            return None;
        }
        let scheme = self.scheme.unwrap_or(Scheme::Http);
        Some(format!("{scheme}://{}", self.address()?))
    }

    pub fn location(&self) -> Option<String> {
        self.url().or_else(|| self.address())
    }

    pub fn viewer(&self, port: Option<u16>) -> Option<Viewer> {
        let program = self.viewer_command.as_ref()?.first()?;
        let tool = std::path::Path::new(program).file_name().map_or_else(
            || program.clone(),
            |name| name.to_string_lossy().into_owned(),
        );
        let url = port.map(|port| format!("http://localhost:{port}"));
        Some(Viewer { tool, port, url })
    }

    pub fn filled_viewer_command(&self, port: u16) -> Option<Vec<String>> {
        let udid = self.environment.get(SIM_UDID).map_or("", String::as_str);
        let port = port.to_string();
        let fill = |arg: &String| arg.replace("{udid}", udid).replace("{port}", &port);
        Some(self.viewer_command.as_ref()?.iter().map(fill).collect())
    }
}

impl Running {
    pub fn forwarded_location(&self, port: u16) -> Option<String> {
        if self.kind == Kind::Simulator {
            return self.launch.viewer(Some(port))?.url;
        }
        let mut launch = self.launch.clone();
        launch.environment.insert(PORT.to_owned(), port.to_string());
        launch.location()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Unplaced {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<Preset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheme: Option<Scheme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer_command: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub environment: BTreeMap<String, String>,
}

impl Unplaced {
    pub fn placed(self, origin: crate::sessions::Origin) -> Launch {
        let Self {
            id,
            name,
            preset,
            open,
            scheme,
            viewer_command,
            environment,
        } = self;
        Launch {
            id,
            name,
            preset,
            open,
            scheme,
            viewer_command,
            environment,
            origin,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Overrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<Preset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheme: Option<Scheme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<String>,
}

impl Overrides {
    pub fn validate(&self) -> Result<()> {
        for port in &self.ports {
            crate::validate::lowercase_name("port", port)?;
        }
        ensure!(
            (self.open.as_ref()).is_none_or(|open| !open.trim().is_empty()),
            "--open needs a command"
        );
        ensure!(
            self.scheme.is_none() || self.preset.is_none_or(|preset| preset == Preset::Web),
            "--scheme applies only to the web preset"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Start {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command: Vec<String>,
    #[serde(default)]
    pub overrides: Overrides,
    #[serde(default)]
    pub queue: bool,
    /// Unique to this start, so the request sent again after a daemon
    /// restart finds the start it began.
    pub launch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<BTreeMap<String, String>>,
}

pub fn last_lines(screen: &str, count: usize) -> Option<String> {
    let lines: Vec<&str> = screen.trim_end().lines().collect();
    let start = lines.len().saturating_sub(count);
    let text = lines[start..].join("\n");
    (!text.is_empty()).then_some(text)
}

/// The `shoal demo` subcommands, which `shoal demo NAME` could not tell
/// apart from a demo of that name.
const RESERVED: &[&str] = &["ls", "screen", "send", "start", "stop"];

pub fn validate(demos: &BTreeMap<String, Demo>) -> Result<()> {
    for (name, demo) in demos {
        validate_name(name).with_context(|| format!("invalid configured demo name: {name}"))?;
        demo.validate()
            .with_context(|| format!("invalid configured demo {name}"))?;
    }
    Ok(())
}

pub fn validate_name(name: &str) -> Result<()> {
    crate::validate::lowercase_name("demo", name)?;
    ensure!(
        !RESERVED.contains(&name),
        "{name} is a shoal demo subcommand"
    );
    Ok(())
}

impl Demo {
    pub fn validate(&self) -> Result<()> {
        argv("cmd", &self.cmd)?;
        if let Some(open) = &self.open {
            argv("open", open)?;
        }
        for port in self.ports.iter().flatten() {
            crate::validate::lowercase_name("port", port)?;
        }
        if let Some(ViewerSetting::Command(viewer)) = &self.viewer {
            argv("viewer", viewer)?;
        }
        self.validate_scheme()?;
        self.validate_viewer()
    }

    pub fn validate_scheme(&self) -> Result<()> {
        ensure!(
            self.scheme.is_none() || self.preset == Some(Preset::Web),
            "scheme applies only to the web preset"
        );
        Ok(())
    }

    pub fn validate_viewer(&self) -> Result<()> {
        ensure!(
            self.viewer.is_none() || self.preset == Some(Preset::Simulator),
            "viewer applies only to the simulator preset"
        );
        Ok(())
    }

    pub fn viewer_command(&self) -> Option<Vec<String>> {
        if self.preset != Some(Preset::Simulator) {
            return None;
        }
        match &self.viewer {
            None | Some(ViewerSetting::Enabled(true)) => {
                Some(DEFAULT_VIEWER.iter().map(|arg| (*arg).to_owned()).collect())
            }
            Some(ViewerSetting::Enabled(false)) => None,
            Some(ViewerSetting::Command(command)) => Some(command.clone()),
        }
    }
}

fn argv(key: &str, argv: &[String]) -> Result<()> {
    ensure!(
        argv.first()
            .is_some_and(|program| !program.trim().is_empty())
            && argv.iter().all(|arg| !arg.contains('\0')),
        "{key} needs a nonempty executable and arguments without NUL bytes"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
