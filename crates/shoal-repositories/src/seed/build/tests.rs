use super::*;
use shoal_core::config::repo::{RepoConfig, parse};

fn config(text: &str) -> RepoConfig {
    parse(text).unwrap()
}

fn named(config: &RepoConfig) -> &[Preset] {
    config.setup.presets.as_deref().unwrap_or_default()
}

fn labels(build: &Build) -> Vec<String> {
    build
        .steps(&[])
        .into_iter()
        .map(|step| step.label)
        .collect()
}

#[test]
fn presets_build_and_keep_what_their_tools_use() {
    let worktree = Path::new("/seed/worktree");
    let presets = config("setup.presets = ['cargo', 'bun']\n");
    let build = Build::of(&presets.setup.seed, named(&presets), worktree).unwrap();
    assert_eq!(
        labels(&build),
        [
            "cargo build --all-targets",
            "cargo test --no-run",
            "cargo check --all-targets",
            "cargo clippy --all-targets",
            "bun install --frozen-lockfile"
        ]
    );
    assert_eq!(
        outputs(&presets.setup.seed, named(&presets)),
        ["target", "node_modules"]
    );

    // A command and paths of the repository's own replace the presets'.
    let own =
        config("setup.presets = ['cargo']\n[setup.seed]\ncommand = 'seed.sh'\npaths = ['out']\n");
    let build = Build::of(&own.setup.seed, named(&own), worktree).unwrap();
    let steps = build.steps(&[]);
    assert_eq!(steps[0].label, "setup.seed.command");
    assert_eq!(steps[0].argv, [worktree.join("seed.sh").into_os_string()]);
    assert_eq!(outputs(&own.setup.seed, named(&own)), ["out"]);
    let none = config("setup.presets = ['xcode']\n");
    assert!(Build::of(&none.setup.seed, named(&none), worktree).is_none());
}

#[test]
fn presets_are_named_once_and_keep_distinct_outputs() {
    for (text, expected) in [
        ("setup.presets = ['npm', 'npm']\n", "twice"),
        (
            "setup.presets = ['npm', 'pnpm']\n",
            "both keep node_modules",
        ),
    ] {
        let error = parse(text).unwrap_err();
        assert!(format!("{error:#}").contains(expected), "{error:#}");
    }
}

#[test]
fn presets_track_the_environment_only_when_every_kept_output_s_tool_does() {
    for (text, expected) in [
        ("setup.presets = ['cargo']\n", true),
        ("setup.presets = ['cargo', 'npm']\n", false),
        ("setup.presets = ['bun']\n", false),
        // Presets without a seed output have no say.
        ("setup.presets = ['cargo', 'go', 'xcode']\n", true),
        // Paths of the repository's own may hold what Shoal never judged.
        (
            "setup.presets = ['zig']\n[setup.seed]\npaths = ['zig-out']\n",
            false,
        ),
        (
            "setup.presets = ['cargo']\n[setup.seed]\npaths = ['target']\n",
            false,
        ),
        // A command of the repository's own may install packages.
        (
            "setup.presets = ['cargo']\n[setup.seed]\ncommand = 'seed.sh'\n",
            false,
        ),
    ] {
        let config = config(text);
        assert_eq!(
            tracks_env(&config.setup.seed, named(&config)),
            expected,
            "{text}"
        );
    }
}

#[test]
fn an_explicit_tracks_env_wins_over_the_presets() {
    for (text, expected) in [
        (
            "setup.presets = ['cargo']\n[setup.seed]\ntracks_env = false\n",
            false,
        ),
        (
            "setup.presets = ['npm']\n[setup.seed]\ntracks_env = true\n",
            true,
        ),
        (
            "[setup.seed]\ncommand = 'seed.sh'\ntracks_env = true\n",
            true,
        ),
    ] {
        let config = config(text);
        assert_eq!(
            tracks_env(&config.setup.seed, named(&config)),
            expected,
            "{text}"
        );
    }
}

/// Settings that `tag` tells apart from others.
fn settings(tag: &str) -> Settings {
    Settings {
        build: Build::Presets(vec![Preset::Cargo, Preset::Bun]),
        paths: vec!["target".into()],
        tracks_env: true,
        environment: BTreeMap::from([("TAG".into(), tag.into())]),
        image: None,
    }
}

#[test]
fn a_reset_runs_before_the_build_and_a_script_has_none() {
    let build = Build::Presets(vec![Preset::Bun, Preset::Cargo]);
    // Without a snapshot, no toolchain is known for what the worktree holds.
    let resets = build.resets(None, &settings("s"), &Toolchains::new());
    assert_eq!(resets, [(Preset::Cargo, Reset::All)]);
    let mut expected = vec!["cargo clean".to_owned()];
    expected.extend(labels(&build));
    let run: Vec<_> = (build.steps(&resets).into_iter())
        .map(|step| step.label)
        .collect();
    assert_eq!(run, expected);
    let script = Build::Script("/seed/worktree/seed.sh".into());
    assert!(
        script
            .resets(None, &settings("s"), &Toolchains::new())
            .is_empty()
    );
    assert!(script.toolchain_steps().is_empty());
}

/// The toolchains a Cargo build saw.
fn rust(version: &str) -> Toolchains {
    Toolchains::from([(Preset::Cargo, format!("rustc {version}\n"))])
}

/// A snapshot built under settings `s` with Rust 1.100, followed by
/// changes to `changed`.
fn previous(changed: &[&str]) -> Previous {
    Previous {
        settings: settings("s"),
        toolchains: rust("1.100"),
        changed: Some(changed.iter().map(|file| (*file).to_owned()).collect()),
    }
}

fn resets(previous: &Previous, tag: &str, toolchains: &Toolchains) -> Vec<(Preset, Reset)> {
    let build = Build::Presets(vec![Preset::Cargo, Preset::Bun]);
    build.resets(Some(previous), &settings(tag), toolchains)
}

#[test]
fn an_unchanged_build_keeps_its_outputs() {
    let changed = previous(&["src/lib.rs", "crates/a/src/Cargo.toml.rs", "bun.lock"]);
    assert!(resets(&changed, "s", &rust("1.100")).is_empty());
}

#[test]
fn a_build_resets_after_a_change_to_what_its_units_hash() {
    for file in ["Cargo.lock", "crates/a/Cargo.toml"] {
        assert_eq!(
            resets(&previous(&["src/lib.rs", file]), "s", &rust("1.100")),
            [(Preset::Cargo, Reset::Own)],
            "{file}"
        );
    }
}

#[test]
fn a_build_resets_its_own_code_under_other_settings_or_an_unknown_commit() {
    let own = [(Preset::Cargo, Reset::Own)];
    assert_eq!(resets(&previous(&[]), "t", &rust("1.100")), own);
    let unknown = Previous {
        changed: None,
        ..previous(&[])
    };
    assert_eq!(resets(&unknown, "s", &rust("1.100")), own);
}

#[test]
fn a_build_under_another_toolchain_resets_everything() {
    let all = [(Preset::Cargo, Reset::All)];
    assert_eq!(resets(&previous(&[]), "s", &rust("1.100.1")), all);
    // Settings and reset files that changed too leave it at everything.
    assert_eq!(resets(&previous(&["Cargo.lock"]), "t", &rust("1.101")), all);
    // A snapshot that recorded no toolchain for the preset.
    let unrecorded = Previous {
        toolchains: Toolchains::new(),
        ..previous(&[])
    };
    assert_eq!(resets(&unrecorded, "s", &rust("1.100")), all);
}

#[test]
fn a_build_in_another_image_resets_everything() {
    let build = Build::Presets(vec![Preset::Cargo, Preset::Bun]);
    let in_image = |id: &str| Settings {
        image: Some(id.into()),
        ..settings("s")
    };
    let all = [(Preset::Cargo, Reset::All)];
    // The same toolchain may link against other system libraries there.
    let on_host = previous(&[]);
    assert_eq!(
        build.resets(Some(&on_host), &in_image("sha256:1"), &rust("1.100")),
        all
    );
    let pushed_again = Previous {
        settings: in_image("sha256:1"),
        ..previous(&[])
    };
    assert_eq!(
        build.resets(Some(&pushed_again), &in_image("sha256:2"), &rust("1.100")),
        all
    );
    assert!((build.resets(Some(&pushed_again), &in_image("sha256:1"), &rust("1.100"))).is_empty());
}
