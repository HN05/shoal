use super::*;
use shoal_core::config::{Config, repo::Settings as Configured};

fn configured(text: &str) -> Configured {
    Config::from_toml(text).unwrap().global_settings().unwrap()
}

/// Each warmed cache with its build and what its snapshot keeps.
fn warmed(text: &str) -> Vec<(String, Build, Outputs)> {
    let settings = configured(text);
    (settings.warmed_caches())
        .map(|(name, cache, warming)| (name.to_owned(), Build::of(warming), outputs(cache)))
        .collect()
}

fn labels(build: &Build) -> Vec<String> {
    (build.steps(&[], Path::new("/seed/worktree")).into_iter())
        .map(|step| step.label)
        .collect()
}

fn copy(path: &str) -> Outputs {
    Outputs {
        paths: vec![path.into()],
        private: true,
    }
}

#[test]
fn each_preset_warms_its_own_cache_and_keeps_what_its_tool_uses() {
    let caches = warmed("setup.presets = ['cargo', 'bun', 'go', 'xcode']\n");
    let names: Vec<_> = caches.iter().map(|(name, ..)| name.as_str()).collect();
    assert_eq!(names, ["preset.cargo-target", "preset.bun", "preset.go"]);
    let (_, cargo, kept) = &caches[0];
    assert_eq!(
        labels(cargo),
        [
            "cargo build --all-targets",
            "cargo test --no-run",
            "cargo check --all-targets",
            "cargo clippy --all-targets",
        ]
    );
    assert_eq!(*kept, copy("target"));
    let (_, bun, kept) = &caches[1];
    assert_eq!(labels(bun), ["bun install --frozen-lockfile"]);
    assert_eq!(*kept, copy("node_modules"));
    // Go warms the directory every workspace shares, so a snapshot keeps
    // none of it.
    let (_, go, kept) = &caches[2];
    assert_eq!(labels(go), ["go build ./..."]);
    assert_eq!(*kept, Outputs::default());
    assert!(warmed("setup.presets = ['xcode']\n").is_empty());
}

#[test]
fn a_cache_s_own_command_runs_a_worktree_path_from_the_worktree() {
    let caches = warmed(
        "setup.caches = ['web', 'tools']\n\
         [caches.web]\naccess = 'copy'\nwarm = ['scripts/warm.sh', '--all']\npaths = ['out']\n\
         [caches.tools]\nwarm = ['npm', 'ci']\n",
    );
    let worktree = Path::new("/seed/worktree");
    let (name, web, kept) = &caches[0];
    assert_eq!(name, "web");
    let steps = web.steps(&[], worktree);
    assert_eq!(steps[0].label, "warm");
    assert_eq!(
        steps[0].argv,
        [
            worktree.join("scripts/warm.sh").into_os_string(),
            "--all".into()
        ]
    );
    assert_eq!(*kept, copy("out"));
    let (name, tools, kept) = &caches[1];
    assert_eq!(name, "tools");
    assert_eq!(tools.steps(&[], worktree)[0].argv, ["npm", "ci"]);
    assert_eq!(*kept, Outputs::default());
    assert!(tools.toolchain_steps().is_empty());
}

#[test]
fn presets_are_named_once_and_keep_distinct_outputs() {
    for (text, expected) in [
        ("setup.presets = ['npm', 'npm']\n", "twice"),
        (
            "setup.presets = ['npm', 'pnpm']\n",
            "both keep node_modules",
        ),
        (
            "setup.presets = ['cargo']\nsetup.caches = ['out']\n\
             [caches.out]\naccess = 'copy'\nwarm = ['make']\npaths = ['target/out']\n",
            "both keep target",
        ),
    ] {
        let error = shoal_core::config::repo::parse(text)
            .and_then(|_| Config::from_toml(text)?.global_settings());
        let error = format!("{:#}", error.unwrap_err());
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn a_cache_tracks_the_environment_as_its_tool_does_unless_it_says_otherwise() {
    let tracks = |text: &str, name: &str| tracks_env(&configured(text).caches[name]);
    assert!(tracks("setup.presets = ['cargo']\n", "preset.cargo-target"));
    assert!(!tracks("setup.presets = ['npm']\n", "preset.npm"));
    // A shared cache's tool addresses its entries by content.
    assert!(tracks("setup.presets = ['go']\n", "preset.go"));
    assert!(tracks(
        "setup.caches = ['web']\n[caches.web]\nwarm = ['make']\n",
        "web"
    ));
    // A copy cache's own command may install anything.
    let copy = "setup.caches = ['web']\n[caches.web]\naccess = 'copy'\nwarm = ['make']\n";
    assert!(!tracks(copy, "web"));
    assert!(tracks(&format!("{copy}tracks_env = true\n"), "web"));
}

fn settings(tag: &str) -> Settings {
    Settings {
        build: Build::Preset(Preset::Cargo),
        outputs: copy("target"),
        tracks_env: true,
        environment: BTreeMap::from([("TAG".into(), tag.into())]),
        image: None,
    }
}

#[test]
fn a_reset_runs_before_the_build_and_a_command_has_none() {
    let build = Build::Preset(Preset::Cargo);
    // Without a snapshot, no toolchain is known for what the worktree holds.
    let resets = build.resets(None, &settings("s"), &Toolchains::new());
    assert_eq!(resets, [(Preset::Cargo, Reset::All)]);
    let mut expected = vec!["cargo clean".to_owned()];
    expected.extend(labels(&build));
    let run: Vec<_> = (build
        .steps(&resets, Path::new("/seed/worktree"))
        .into_iter())
    .map(|step| step.label)
    .collect();
    assert_eq!(run, expected);
    let command = Build::Command(vec!["seed.sh".into()]);
    assert!(
        command
            .resets(None, &settings("s"), &Toolchains::new())
            .is_empty()
    );
    assert!(command.toolchain_steps().is_empty());
    assert!(!command.reads_input("Cargo.lock"));
    assert!(Build::Preset(Preset::Npm).toolchain_steps().is_empty());
}

fn rust(version: &str) -> Toolchains {
    Toolchains::from([(Preset::Cargo, format!("rustc {version}\n"))])
}

fn previous(changed: &[&str]) -> Previous {
    Previous {
        settings: settings("s"),
        toolchains: rust("1.100"),
        changed: Some(changed.iter().map(|file| (*file).to_owned()).collect()),
    }
}

fn resets(previous: &Previous, tag: &str, toolchains: &Toolchains) -> Vec<(Preset, Reset)> {
    Build::Preset(Preset::Cargo).resets(Some(previous), &settings(tag), toolchains)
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
    let build = Build::Preset(Preset::Cargo);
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
