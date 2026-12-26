use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsString,
    path::Path,
};

use serde::{Deserialize, Serialize};

use shoal_core::{
    config::repo::{Cache, Warming},
    presets::{Preset, Reset, WarmCommand},
};

pub type Toolchains = HashMap<Preset, String>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Build {
    /// A cache's own `warm` command.
    Command(Vec<String>),
    Preset(Preset),
}

/// What a snapshot keeps of the build's outputs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outputs {
    /// Relative to the worktree.
    pub paths: Vec<String>,
    /// Whether the cache's private directory is one.
    pub private: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub build: Build,
    pub outputs: Outputs,
    pub tracks_env: bool,
    pub environment: BTreeMap<String, OsString>,
    /// Names the image's content; none for a build on the host.
    pub image: Option<String>,
}

#[derive(Debug)]
pub struct Step {
    pub label: String,
    pub argv: Vec<OsString>,
    pub soft: bool,
}

pub struct Previous {
    pub settings: Settings,
    pub toolchains: Toolchains,
    /// `None` when the repository no longer has that commit.
    pub changed: Option<HashSet<String>>,
}

impl Build {
    pub fn of(warming: Warming<'_>) -> Self {
        match warming {
            Warming::Command(argv) => Self::Command(argv.to_vec()),
            Warming::Preset(preset) => Self::Preset(preset),
        }
    }

    pub fn toolchain_steps(&self) -> Vec<(Preset, Step)> {
        self.preset()
            .and_then(|preset| Some((preset, required(preset.toolchain_command()?))))
            .into_iter()
            .collect()
    }

    /// All of the preset's when no snapshot exists, since no toolchain is
    /// known for it.
    pub fn resets(
        &self,
        previous: Option<&Previous>,
        settings: &Settings,
        toolchains: &Toolchains,
    ) -> Vec<(Preset, Reset)> {
        self.preset()
            .and_then(|preset| {
                let reset = match previous {
                    None => Reset::All,
                    Some(previous) => previous.outdated(preset, settings, toolchains)?,
                };
                preset.reset_command(reset).map(|_| (preset, reset))
            })
            .into_iter()
            .collect()
    }

    /// A command whose program names a path runs it from `worktree`.
    pub fn steps(&self, resets: &[(Preset, Reset)], worktree: &Path) -> Vec<Step> {
        match self {
            Self::Command(argv) => {
                let mut argv: Vec<OsString> = argv.iter().map(OsString::from).collect();
                if Path::new(&argv[0]).components().count() > 1 {
                    argv[0] = worktree.join(&argv[0]).into_os_string();
                }
                vec![Step {
                    label: "warm".into(),
                    argv,
                    soft: false,
                }]
            }
            Self::Preset(preset) => (resets.iter())
                .filter_map(|(preset, reset)| preset.reset_command(*reset))
                .map(required)
                .chain(preset.warm_commands().iter().map(step))
                .collect(),
        }
    }

    /// A command of the repository's own names none.
    pub fn reads_input(&self, file: &str) -> bool {
        self.preset().is_some_and(|preset| preset.reads_input(file))
    }

    fn preset(&self) -> Option<Preset> {
        match self {
            Self::Command(_) => None,
            Self::Preset(preset) => Some(*preset),
        }
    }
}

impl Previous {
    /// What a build under `settings` and `toolchains` resets of `preset`'s
    /// outputs from this build: all of them under another toolchain or in
    /// another image, whose system libraries may differ under the same
    /// toolchain, its own code's under other settings or when its reset
    /// files may have changed, else nothing.
    fn outdated(
        &self,
        preset: Preset,
        settings: &Settings,
        toolchains: &Toolchains,
    ) -> Option<Reset> {
        if self.toolchains.get(&preset) != toolchains.get(&preset)
            || self.settings.image != settings.image
        {
            return Some(Reset::All);
        }
        (self.settings != *settings || self.may_have_changed(preset)).then_some(Reset::Own)
    }

    /// Unknown once the repository lost its commit.
    fn may_have_changed(&self, preset: Preset) -> bool {
        (self.changed.as_ref())
            .is_none_or(|changed| changed.iter().any(|file| preset.reads_input(file)))
    }
}

pub fn outputs(cache: &Cache) -> Outputs {
    Outputs {
        paths: cache.paths.clone(),
        private: cache.is_copy(),
    }
}

/// Whether what warming made serves work under another `[env]`: a copy
/// cache's tool rebuilds what the change affects where the cache says so,
/// as a preset's does, and a shared cache's tool addresses its entries by
/// content.
pub fn tracks_env(cache: &Cache) -> bool {
    cache.tracks_env.unwrap_or(!cache.is_copy())
}

fn step(command: &WarmCommand) -> Step {
    Step {
        soft: command.is_soft(),
        ..required(command.argv())
    }
}

fn required(argv: &[&str]) -> Step {
    Step {
        label: argv.join(" "),
        argv: argv.iter().map(OsString::from).collect(),
        soft: false,
    }
}

#[cfg(test)]
mod tests;
