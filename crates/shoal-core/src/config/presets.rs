use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use shoal_states::states;

use crate::config::repo::{Cache, CacheScope};

pub(crate) const CARGO_CACHE: &str = "preset.cargo";
/// The `CARGO_HOME` that work in a workspace's containers shares.
pub const CARGO_HOME_CACHE: &str = "preset.cargo-home";
pub(crate) const XCODE_FILES_CACHE: &str = "preset.xcode-files";
pub const XCODE_CACHE: &str = "preset.xcode";
/// The preset caches that hold only a preset's own files, which emptying
/// caches keeps since it frees nothing there.
pub(crate) const KEPT_CACHES: &[&str] = &[CARGO_CACHE, XCODE_FILES_CACHE];

states!(
    Preset {
        Cargo => "cargo",
        Npm => "npm",
        Pnpm => "pnpm",
        Yarn => "yarn",
        Bun => "bun",
        Go => "go",
        Xcode => "xcode",
        Zig => "zig",
        Ccache => "ccache",
    }
);

#[derive(Debug, Clone, Copy)]
pub enum SeedCommand {
    Required(&'static [&'static str]),
    /// A command after whose non-zero exit the build goes on, and keeps the
    /// outputs of its other commands.
    Soft(&'static [&'static str]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reset {
    /// What it made of the repository's own code, so third-party outputs
    /// the build would reuse stay.
    Own,
    /// Everything, since another toolchain reuses none of it.
    All,
}

impl SeedCommand {
    pub fn argv(self) -> &'static [&'static str] {
        match self {
            Self::Required(argv) | Self::Soft(argv) => argv,
        }
    }

    pub fn is_soft(self) -> bool {
        matches!(self, Self::Soft(_))
    }
}

impl Preset {
    /// The seed build's commands, in order, or none when the preset has no
    /// usual build. The package managers' commands reproduce the committed
    /// lockfile exactly and fail without one; Yarn 2 and later read
    /// `--frozen-lockfile` as `--immutable`.
    pub fn seed_commands(self) -> &'static [SeedCommand] {
        use SeedCommand::{Required, Soft};
        match self {
            Self::Cargo => &[
                Required(&["cargo", "build", "--all-targets"]),
                Required(&["cargo", "test", "--no-run"]),
                Required(&["cargo", "check", "--all-targets"]),
                // Its outputs serve only clippy runs, and clippy is an
                // optional component, which a toolchain can lack.
                Soft(&["cargo", "clippy", "--all-targets"]),
            ],
            Self::Npm => &[Required(&["npm", "ci"])],
            Self::Pnpm => &[Required(&["pnpm", "install", "--frozen-lockfile"])],
            Self::Yarn => &[Required(&["yarn", "install", "--frozen-lockfile"])],
            Self::Bun => &[Required(&["bun", "install", "--frozen-lockfile"])],
            Self::Go => &[Required(&["go", "build", "./..."])],
            Self::Zig => &[Required(&["zig", "build"])],
            // Building needs a scheme, and Xcode's outputs record their path;
            // C builds have no usual command.
            Self::Xcode | Self::Ccache => &[],
        }
    }

    /// The command that deletes what `reset` covers of the seed build's
    /// outputs, run before a build whose outputs would otherwise keep
    /// earlier builds beside it. Cargo never deletes a unit whose hash
    /// changed.
    pub fn reset_command(self, reset: Reset) -> Option<&'static [&'static str]> {
        match (self, reset) {
            (Self::Cargo, Reset::Own) => Some(&["cargo", "clean", "--workspace"]),
            (Self::Cargo, Reset::All) => Some(&["cargo", "clean"]),
            _ => None,
        }
    }

    pub fn toolchain_command(self) -> Option<&'static [&'static str]> {
        match self {
            Self::Cargo => Some(&["rustc", "-vV"]),
            _ => None,
        }
    }

    /// The worktree-relative files that decide what the tool builds or
    /// installs besides the repository's own code: a change to one makes
    /// the seed build run [`Self::reset_command`] first, and two commits
    /// that agree on them share their third-party outputs. A leading `**/`
    /// names the file in any directory.
    pub fn build_inputs(self) -> &'static [&'static str] {
        match self {
            Self::Cargo => &[
                "Cargo.lock",
                "**/Cargo.toml",
                "rust-toolchain",
                "rust-toolchain.toml",
                ".cargo/config",
                ".cargo/config.toml",
            ],
            Self::Npm => &["package-lock.json", "**/package.json", ".npmrc"],
            Self::Pnpm => &[
                "pnpm-lock.yaml",
                "pnpm-workspace.yaml",
                "**/package.json",
                ".npmrc",
            ],
            Self::Yarn => &["yarn.lock", "**/package.json", ".yarnrc", ".yarnrc.yml"],
            Self::Bun => &["bun.lock", "bun.lockb", "**/package.json", "bunfig.toml"],
            Self::Go | Self::Xcode | Self::Zig | Self::Ccache => &[],
        }
    }

    /// Whether the Git path `file` is one of [`Self::build_inputs`].
    pub fn reads_input(self, file: &str) -> bool {
        (self.build_inputs().iter()).any(|pattern| match pattern.strip_prefix("**/") {
            Some(name) => file.rsplit_once('/').map_or(file, |(_, last)| last) == name,
            None => file == *pattern,
        })
    }

    /// The worktree-relative seed output new workspaces start with, if the
    /// build keeps one inside the worktree.
    pub fn seed_output(self) -> Option<&'static str> {
        match self {
            Self::Cargo => Some("target"),
            Self::Npm | Self::Pnpm | Self::Yarn | Self::Bun => Some("node_modules"),
            Self::Go | Self::Xcode | Self::Zig | Self::Ccache => None,
        }
    }

    /// Whether the tool that builds [`Self::seed_output`] rebuilds what an
    /// `[env]` change affects, or `None` without a seed output. Cargo's
    /// fingerprints record each unit's environment; a package manager
    /// installs other packages under another `NODE_ENV` and keeps no record.
    pub fn seed_tracks_env(self) -> Option<bool> {
        match self {
            Self::Cargo => Some(true),
            Self::Npm | Self::Pnpm | Self::Yarn | Self::Bun => Some(false),
            Self::Go | Self::Xcode | Self::Zig | Self::Ccache => None,
        }
    }

    /// Variables the preset sets where `[env]` does not, rendered like
    /// `[env]`. Go's cache keys include a package's directory unless paths
    /// are trimmed; ccache's, the compiler's working directory and paths
    /// outside its base directory.
    fn environment(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Cargo => &[
                (
                    "RUSTC_WORKSPACE_WRAPPER",
                    "{cache.preset.cargo}/rustc-workspace-wrapper",
                ),
                ("RUSTC_WRAPPER", "{cache.preset.cargo}/rustc-clippy-wrapper"),
            ],
            Self::Go => &[("GOFLAGS", "-trimpath")],
            Self::Xcode => &[
                (
                    "XCODE_XCCONFIG_FILE",
                    "{cache.preset.xcode-files}/shoal.xcconfig",
                ),
                (crate::env::PATH_PREFIX, "{cache.preset.xcode-files}/bin"),
            ],
            Self::Zig => &[("ZIG_LOCAL_CACHE_DIR", "{cache.preset.zig}")],
            Self::Ccache => &[
                ("CCACHE_BASEDIR", "{workspace_path}"),
                ("CCACHE_NOHASHDIR", "true"),
                ("CMAKE_C_COMPILER_LAUNCHER", "ccache"),
                ("CMAKE_CXX_COMPILER_LAUNCHER", "ccache"),
            ],
            _ => &[],
        }
    }

    /// Variables the preset gives CI jobs on Shoal's runner. Cargo builds
    /// without incremental compilation under `CI`, which runners set, and
    /// would then rebuild every crate the seed built incrementally.
    fn job_environment(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Cargo => &[("CARGO_INCREMENTAL", "1")],
            _ => &[],
        }
    }

    /// Variables the preset gives work in a workspace's containers, a
    /// `[shoal, docker]` job and a seed build in an image, rendered like
    /// `[env]`. Cargo's fingerprints of dependencies record their sources'
    /// absolute paths, so that work shares one `CARGO_HOME` at one path,
    /// with its download lock. A workspace on the host keeps its own.
    fn container_environment(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Cargo => &[("CARGO_HOME", "{cache.preset.cargo-home}")],
            _ => &[],
        }
    }

    pub(crate) fn mcp_servers(self) -> &'static [(&'static str, &'static [&'static str])] {
        match self {
            Self::Xcode => &[("xcode", &["xcrun", "mcpbridge"])],
            _ => &[],
        }
    }

    /// The shared caches the preset keeps its files and data in. Configured
    /// cache names cannot contain a dot, so only the preset prepares them.
    fn caches(self) -> &'static [&'static str] {
        match self {
            Self::Cargo => &[CARGO_CACHE, CARGO_HOME_CACHE],
            Self::Xcode => &[XCODE_FILES_CACHE, XCODE_CACHE],
            Self::Zig => &["preset.zig"],
            _ => &[],
        }
    }
}

pub(crate) fn caches(
    presets: &[Preset],
    mut caches: BTreeMap<String, Cache>,
) -> BTreeMap<String, Cache> {
    for name in presets
        .iter()
        .flat_map(|preset| preset.caches().iter().copied())
    {
        caches.insert(
            name.to_owned(),
            Cache {
                scope: CacheScope::Shared,
            },
        );
    }
    caches
}

pub(crate) fn environment(
    presets: &[Preset],
    mut env: BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    for (name, value) in presets.iter().flat_map(|preset| preset.environment()) {
        env.entry((*name).to_owned())
            .or_insert_with(|| (*value).to_owned());
    }
    env
}

pub fn job_environment(
    presets: &[Preset],
    env: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    presets
        .iter()
        .flat_map(|preset| preset.job_environment())
        .filter(|(name, _)| !env.contains_key(*name))
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

/// The variables `presets` give work in a workspace's containers where
/// `env` does not set them, unrendered.
pub fn container_environment(
    presets: &[Preset],
    env: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    presets
        .iter()
        .flat_map(|preset| preset.container_environment())
        .filter(|(name, _)| !env.contains_key(*name))
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

pub(crate) fn validate(presets: &[Preset]) -> Result<()> {
    for (index, preset) in presets.iter().enumerate() {
        for earlier in &presets[..index] {
            ensure!(earlier != preset, "presets names {preset} twice");
            if let Some(output) = preset.seed_output() {
                ensure!(
                    earlier.seed_output() != Some(output),
                    "presets {earlier} and {preset} both keep {output}"
                );
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
