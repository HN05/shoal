use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsString,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use shoal_core::{
    config::repo::Seed,
    presets::{Preset, Reset, SeedCommand},
};

pub type Toolchains = HashMap<Preset, String>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Build {
    Script(PathBuf),
    Presets(Vec<Preset>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub build: Build,
    pub paths: Vec<String>,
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
    pub fn of(seed: &Seed, presets: &[Preset], worktree: &Path) -> Option<Self> {
        if !seed.builds(presets) {
            return None;
        }
        Some(match &seed.command {
            Some(command) => Self::Script(worktree.join(command)),
            None => Self::Presets(Seed::building_presets(presets)),
        })
    }

    pub fn toolchain_steps(&self) -> Vec<(Preset, Step)> {
        self.presets()
            .iter()
            .filter_map(|preset| Some((*preset, required(preset.toolchain_command()?))))
            .collect()
    }

    /// All of every preset's when no snapshot exists, since no toolchain is
    /// known for them.
    pub fn resets(
        &self,
        previous: Option<&Previous>,
        settings: &Settings,
        toolchains: &Toolchains,
    ) -> Vec<(Preset, Reset)> {
        self.presets()
            .iter()
            .filter_map(|preset| {
                let reset = match previous {
                    None => Reset::All,
                    Some(previous) => previous.outdated(*preset, settings, toolchains)?,
                };
                preset.reset_command(reset).map(|_| (*preset, reset))
            })
            .collect()
    }

    pub fn steps(&self, resets: &[(Preset, Reset)]) -> Vec<Step> {
        match self {
            Self::Script(command) => vec![Step {
                label: "setup.seed.command".into(),
                argv: vec![command.into()],
                soft: false,
            }],
            Self::Presets(presets) => (resets.iter())
                .filter_map(|(preset, reset)| preset.reset_command(*reset))
                .map(required)
                .chain(
                    (presets.iter())
                        .flat_map(|preset| preset.seed_commands())
                        .map(step),
                )
                .collect(),
        }
    }

    /// A command of the repository's own names none.
    pub fn reads_input(&self, file: &str) -> bool {
        (self.presets().iter()).any(|preset| preset.reads_input(file))
    }

    fn presets(&self) -> &[Preset] {
        match self {
            Self::Script(_) => &[],
            Self::Presets(presets) => presets,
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

pub fn outputs(seed: &Seed, presets: &[Preset]) -> Vec<String> {
    if !seed.paths.is_empty() {
        return seed.paths.clone();
    }
    presets
        .iter()
        .filter_map(|preset| preset.seed_output().map(str::to_owned))
        .collect()
}

/// Whether the seed's build tool rebuilds what an `[env]` change affects:
/// `seed.tracks_env`, else whether the presets' outputs are the seed's and
/// every preset that keeps one says so. A seed command or `seed.paths` of
/// the repository's own may hold what no preset's tool built.
pub fn tracks_env(seed: &Seed, presets: &[Preset]) -> bool {
    seed.tracks_env.unwrap_or_else(|| {
        seed.command.is_none()
            && seed.paths.is_empty()
            && (presets.iter())
                .filter_map(|preset| preset.seed_tracks_env())
                .all(|tracks| tracks)
    })
}

fn step(command: &SeedCommand) -> Step {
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
