use std::collections::BTreeMap;

use super::*;
use crate::seed::build::{self, Settings};

fn build(commit: &str, tag: &str) -> Build {
    let settings = Settings {
        build: build::Build::Command(vec!["seed.sh".into()]),
        outputs: build::Outputs::default(),
        tracks_env: true,
        environment: BTreeMap::from([("TAG".into(), tag.into())]),
        image: None,
    };
    Build {
        commit: commit.into(),
        settings,
        needed: BTreeMap::new(),
    }
}

/// `build` after it started from `needed`'s snapshot of `deps`.
fn after(build: Build, needed: Build) -> Build {
    let needed = BTreeMap::from([("deps".to_owned(), needed)]);
    Build { needed, ..build }
}

#[test]
fn a_newer_snapshot_of_a_needed_cache_builds_again() {
    let earlier = after(build("b", "s"), build("a", "s"));
    let wanted = after(build("b", "s"), build("b", "s"));
    assert_eq!(refresh(&wanted, Some(&earlier), None), Refresh::Build);
    assert_eq!(refresh(&wanted, Some(&wanted), None), Refresh::Current);
    // It may have failed for want of the outputs that arrived since.
    let cold = build("b", "s");
    assert_eq!(refresh(&wanted, None, Some(&cold)), Refresh::Build);
}

#[test]
fn a_tip_the_snapshot_lacks_builds() {
    let wanted = build("b", "s");
    let installed = build("a", "s");
    assert_eq!(refresh(&wanted, Some(&installed), None), Refresh::Build);
    assert_eq!(refresh(&wanted, None, None), Refresh::Build);
}

#[test]
fn other_settings_at_the_snapshot_s_commit_build() {
    let installed = build("a", "s");
    assert_eq!(
        refresh(&build("a", "t"), Some(&installed), None),
        Refresh::Build
    );
}

#[test]
fn the_snapshot_s_own_build_is_current_and_forgets_a_failure() {
    let wanted = build("a", "s");
    let decided = refresh(&wanted, Some(&wanted), Some(&build("b", "s")));
    assert_eq!(decided, Refresh::Current);
    assert!(!decided.keeps_failure());
}

#[test]
fn the_failed_build_waits_and_another_forgets_it() {
    let failed = build("b", "s");
    let decided = refresh(&failed, Some(&build("a", "s")), Some(&failed));
    assert_eq!(decided, Refresh::RepeatsFailure);
    assert!(decided.keeps_failure());
    let decided = refresh(&build("c", "s"), Some(&build("a", "s")), Some(&failed));
    assert_eq!(decided, Refresh::Build);
    assert!(!decided.keeps_failure());
}
