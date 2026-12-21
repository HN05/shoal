use std::path::PathBuf;

use shoal_protocol::{config::check::FileLayer, hub::shared_config::FileName};

use super::{Config, Shared};
use crate::{env::Environment, paths::Paths};

/// A Lua file that Shoal's Rex server loads over Shoal's defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RexLayer {
    pub source: RexSource,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RexSource {
    Personal,
    Shared,
    Machine,
}

impl From<RexSource> for FileLayer {
    fn from(source: RexSource) -> Self {
        match source {
            RexSource::Personal => Self::PersonalRex,
            RexSource::Shared => Self::SharedRex,
            RexSource::Machine => Self::MachineRex,
        }
    }
}

impl RexLayer {
    /// The files the server loads, lowest first: the personal Rex config
    /// where `inherit` asks for it, then `shared/rex.lua` and `rex.lua` in
    /// Shoal's config directory. A file may be missing.
    pub fn all(paths: &Paths, inherit: bool, env: &Environment) -> Vec<Self> {
        let personal = (inherit.then(|| personal_config(env)).flatten()).map(|path| Self {
            source: RexSource::Personal,
            path,
        });
        let shared = Self {
            source: RexSource::Shared,
            path: Shared::file(paths, &FileName::Rex),
        };
        let machine = Self {
            source: RexSource::Machine,
            path: Config::path(paths).with_file_name("rex.lua"),
        };
        personal.into_iter().chain([shared, machine]).collect()
    }
}

impl Config {
    /// Whether Shoal's Rex server loads the personal Rex config, which
    /// only the global and shared configs set.
    pub fn inherits_rex_config(&self) -> bool {
        self.global_settings()
            .is_ok_and(|settings| settings.terminal.rex.inherit_config)
    }
}

/// The file a personal Rex server reads, as Rex finds it: `REX_CONFIG`,
/// else `rex/init.lua` in the XDG config directory.
fn personal_config(env: &Environment) -> Option<PathBuf> {
    if let Some(file) = env.var_os("REX_CONFIG").filter(|file| !file.is_empty()) {
        return Some(file.into());
    }
    let directory = match env
        .var_os("XDG_CONFIG_HOME")
        .filter(|home| !home.is_empty())
    {
        Some(home) => PathBuf::from(home),
        None => env.home().ok()?.join(".config"),
    };
    Some(directory.join("rex/init.lua"))
}

#[cfg(test)]
mod tests;
