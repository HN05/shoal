use std::collections::BTreeMap;

use super::*;
use crate::seed::build::Build;
use shoal_core::presets::Preset;

/// The settings of a Cargo build, which tracks its environment, under
/// `CARGO_BUILD_JOBS=6`.
fn cargo() -> Settings {
    Settings {
        build: Build::Presets(vec![Preset::Cargo]),
        paths: vec!["target".into()],
        tracks_env: true,
        environment: BTreeMap::from([("CARGO_BUILD_JOBS".into(), "6".into())]),
    }
}

/// `settings` with `[env]` set to `env`.
fn with_env(settings: Settings, env: &[(&str, &str)]) -> Settings {
    let environment = (env.iter())
        .map(|(key, value)| ((*key).to_owned(), (*value).into()))
        .collect();
    Settings {
        environment,
        ..settings
    }
}

#[test]
fn the_same_settings_start_from_the_snapshot() {
    assert_eq!(differences(&cargo(), &cargo()), []);
}

#[test]
fn another_env_starts_from_the_snapshot_when_the_tool_tracks_it() {
    let workspace = with_env(cargo(), &[("RUSTFLAGS", "-Dwarnings")]);
    assert_eq!(differences(&workspace, &cargo()), []);
}

#[test]
fn another_env_keeps_the_snapshot_away_when_the_tool_does_not_track_it() {
    let npm = Settings {
        build: Build::Presets(vec![Preset::Npm]),
        paths: vec!["node_modules".into()],
        tracks_env: false,
        ..cargo()
    };
    let snapshot = with_env(npm.clone(), &[("NODE_ENV", "test"), ("CI", "1")]);
    let workspace = with_env(npm, &[("NODE_ENV", "production"), ("TZ", "UTC")]);
    let keys = ["CI", "NODE_ENV", "TZ"].map(str::to_owned);
    assert_eq!(
        differences(&workspace, &snapshot),
        [Difference::Env(BTreeSet::from(keys))]
    );
}

#[test]
fn another_build_paths_or_tracks_env_keep_the_snapshot_away() {
    let script = Settings {
        build: Build::Script("/seed/worktree/seed.sh".into()),
        ..cargo()
    };
    assert_eq!(differences(&script, &cargo()), [Difference::Build]);
    let paths = Settings {
        paths: vec!["target".into(), "out".into()],
        ..cargo()
    };
    assert_eq!(differences(&paths, &cargo()), [Difference::Paths]);
    // A snapshot whose tool tracked [env] says nothing about one that
    // does not, whatever [env] holds.
    let untracked = Settings {
        tracks_env: false,
        ..with_env(cargo(), &[])
    };
    assert_eq!(differences(&untracked, &cargo()), [Difference::TracksEnv]);
}

#[test]
fn a_difference_names_env_keys_and_never_their_values() {
    let keys = BTreeSet::from(["CI", "NODE_ENV"].map(str::to_owned));
    assert_eq!(Difference::Env(keys).to_string(), "[env] CI, NODE_ENV");
}
