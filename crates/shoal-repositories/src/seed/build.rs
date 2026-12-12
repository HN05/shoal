//! What a seed build runs and keeps.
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

/// The output of each preset's toolchain command, as a build ran it.
pub type Toolchains = HashMap<Preset, String>;

/// The commands a seed build runs in its worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Build {
    Script(PathBuf),
    Presets(Vec<Preset>),
}

/// What a seed build depends on besides its commit, which its snapshot
/// records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub build: Build,
    /// The outputs new workspaces start with.
    pub paths: Vec<String>,
    /// Whether the build tool rebuilds what an `[env]` change affects.
    pub tracks_env: bool,
    /// The `[env]` the build runs under, rendered for the seed worktree.
    pub environment: BTreeMap<String, OsString>,
    /// The ID of the container image the build runs in, which names its
    /// content; none for a build on the host.
    pub image: Option<String>,
}

/// One command of a seed build, and how errors and the log name it.
#[derive(Debug)]
pub struct Step {
    pub label: String,
    pub argv: Vec<OsString>,
    /// Whether the build goes on, keeping its outputs, when the command
    /// exits non-zero.
    pub soft: bool,
}

/// What the current snapshot was built from, as the next build compares it.
pub struct Previous {
    pub settings: Settings,
    pub toolchains: Toolchains,
    /// The tracked files that changed since its commit, or `None` when the
    /// repository no longer has that commit.
    pub changed: Option<HashSet<String>>,
}

impl Build {
    /// The build `seed` and `presets` describe for the seed worktree, or
    /// `None` when they name neither a command nor a preset.
    pub fn of(seed: &Seed, presets: &[Preset], worktree: &Path) -> Option<Self> {
        let building: Vec<_> = presets
            .iter()
            .copied()
            .filter(|preset| !preset.seed_commands().is_empty())
            .collect();
        match &seed.command {
            Some(command) => Some(Self::Script(worktree.join(command))),
            None if building.is_empty() => None,
            None => Some(Self::Presets(building)),
        }
    }

    /// The commands that name each preset's toolchain.
    pub fn toolchain_steps(&self) -> Vec<(Preset, Step)> {
        self.presets()
            .iter()
            .filter_map(|preset| Some((*preset, required(preset.toolchain_command()?))))
            .collect()
    }

    /// The presets whose outputs the build resets first, each with what it
    /// deletes: all of every preset's when no snapshot exists, since no
    /// toolchain is known for them, else what [`Previous::outdated`] says.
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

    /// The commands to run, in order: the reset of each of `resets`, then
    /// the build's own.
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

    /// Whether `preset`'s reset files changed since this build, which is
    /// unknown once the repository lost its commit.
    fn may_have_changed(&self, preset: Preset) -> bool {
        self.changed.as_ref().is_none_or(|changed| {
            changed
                .iter()
                .any(|file| (preset.reset_files().iter()).any(|pattern| names(pattern, file)))
        })
    }
}

/// The outputs new workspaces start with: `seed.paths`, or else each
/// preset's.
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

/// Whether the worktree-relative `pattern`, which names a file in any
/// directory after a leading `**/`, names `file` as Git lists it.
fn names(pattern: &str, file: &str) -> bool {
    match pattern.strip_prefix("**/") {
        Some(name) => file
            .rsplit_once('/')
            .map_or(file, |(_, last)| last)
            .eq(name),
        None => file == pattern,
    }
}

fn step(command: &SeedCommand) -> Step {
    Step {
        soft: command.is_soft(),
        ..required(command.argv())
    }
}

/// `argv` as a step whose failure fails the build.
fn required(argv: &[&str]) -> Step {
    Step {
        label: argv.join(" "),
        argv: argv.iter().map(OsString::from).collect(),
        soft: false,
    }
}

#[cfg(test)]
mod tests;
