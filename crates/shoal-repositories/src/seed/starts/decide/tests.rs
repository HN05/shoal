use std::collections::BTreeMap;

use proptest::strategy::Strategy as _;

use super::*;
use crate::seed::build::{Build, Outputs};
use shoal_core::presets::Preset;

fn kept(paths: &[&str]) -> Outputs {
    Outputs {
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        private: true,
    }
}

fn cargo() -> Settings {
    Settings {
        build: Build::Preset(Preset::Cargo),
        outputs: kept(&["target"]),
        tracks_env: true,
        environment: BTreeMap::from([("CARGO_BUILD_JOBS".into(), "6".into())]),
        image: None,
    }
}

fn in_image(settings: Settings, id: &str) -> Settings {
    Settings {
        image: Some(id.into()),
        ..settings
    }
}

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
fn only_the_image_a_snapshot_was_built_in_starts_from_it() {
    let snapshot = in_image(cargo(), "sha256:1");
    assert_eq!(differences(&in_image(cargo(), "sha256:1"), &snapshot), []);
    assert_eq!(
        differences(&in_image(cargo(), "sha256:2"), &snapshot),
        [Difference::Image]
    );
    assert_eq!(differences(&cargo(), &snapshot), [Difference::Image]);
    assert_eq!(differences(&snapshot, &cargo()), [Difference::Image]);
}

#[test]
fn another_env_starts_from_the_snapshot_when_the_tool_tracks_it() {
    let workspace = with_env(cargo(), &[("RUSTFLAGS", "-Dwarnings")]);
    assert_eq!(differences(&workspace, &cargo()), []);
}

#[test]
fn another_env_keeps_the_snapshot_away_when_the_tool_does_not_track_it() {
    let npm = Settings {
        build: Build::Preset(Preset::Npm),
        outputs: kept(&["node_modules"]),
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
fn another_build_outputs_or_tracks_env_keep_the_snapshot_away() {
    let command = Settings {
        build: Build::Command(vec!["./seed.sh".into()]),
        ..cargo()
    };
    assert_eq!(differences(&command, &cargo()), [Difference::Build]);
    let paths = Settings {
        outputs: kept(&["target", "out"]),
        ..cargo()
    };
    assert_eq!(differences(&paths, &cargo()), [Difference::Paths]);
    // A shared cache's snapshot keeps no private directory.
    let shared = Settings {
        outputs: Outputs {
            private: false,
            ..kept(&["target"])
        },
        ..cargo()
    };
    assert_eq!(differences(&shared, &cargo()), [Difference::Paths]);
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

/// Two drawn ones often agree in some parts and differ in others.
fn settings() -> impl proptest::strategy::Strategy<Value = Settings> {
    let builds = proptest::sample::select(vec![
        Build::Preset(Preset::Cargo),
        Build::Preset(Preset::Npm),
        Build::Command(vec!["./seed.sh".into()]),
    ]);
    let paths = proptest::sample::subsequence(vec!["target", "node_modules"], 0..=2);
    let keys = proptest::sample::select(vec!["CI", "NODE_ENV", "RUSTFLAGS"]);
    let values = proptest::sample::select(vec!["0", "1"]);
    let environment = proptest::collection::btree_map(keys, values, 0..3);
    let images = proptest::option::of(proptest::sample::select(vec!["sha256:1", "sha256:2"]));
    let outputs = (paths, proptest::bool::ANY);
    (builds, outputs, proptest::bool::ANY, environment, images).prop_map(
        |(build, (paths, private), tracks_env, environment, image)| Settings {
            build,
            outputs: Outputs {
                paths: paths.into_iter().map(str::to_owned).collect(),
                private,
            },
            tracks_env,
            environment: (environment.into_iter())
                .map(|(key, value)| (key.to_owned(), value.into()))
                .collect(),
            image: image.map(str::to_owned),
        },
    )
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn the_same_settings_never_differ(settings in settings()) {
        proptest::prop_assert_eq!(differences(&settings, &settings), []);
    }

    #[test]
    fn differences_are_symmetric_and_name_every_part_that_counts(
        workspace in settings(),
        snapshot in settings(),
    ) {
        let found = differences(&workspace, &snapshot);
        proptest::prop_assert_eq!(&found, &differences(&snapshot, &workspace));
        let env_counts = !(workspace.tracks_env && snapshot.tracks_env);
        let agree = workspace.image == snapshot.image
            && workspace.build == snapshot.build
            && workspace.outputs == snapshot.outputs
            && workspace.tracks_env == snapshot.tracks_env
            && (!env_counts || workspace.environment == snapshot.environment);
        proptest::prop_assert_eq!(found.is_empty(), agree);
    }
}
