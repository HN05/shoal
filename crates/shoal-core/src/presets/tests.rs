use std::{collections::BTreeMap, fs};

use super::*;
use crate::config::presets::{environment, job_environment};

#[test]
fn preset_variables_give_way_to_configured_ones() {
    let configured = BTreeMap::from([
        ("GOFLAGS".to_owned(), "-mod=vendor".to_owned()),
        ("GOCACHE".to_owned(), "/srv/go".to_owned()),
    ]);
    assert_eq!(environment(&[Preset::Go], configured.clone()), configured);
    assert_eq!(
        environment(&[Preset::Cargo, Preset::Go], BTreeMap::new())["GOFLAGS"],
        "-trimpath"
    );
}

#[test]
fn preset_job_variables_give_way_to_configured_ones() {
    let none = BTreeMap::new();
    assert_eq!(
        job_environment(&[Preset::Go, Preset::Cargo], &none),
        BTreeMap::from([("CARGO_INCREMENTAL".to_owned(), "1".to_owned())])
    );
    let configured = BTreeMap::from([("CARGO_INCREMENTAL".to_owned(), "0".to_owned())]);
    assert!(job_environment(&[Preset::Cargo], &configured).is_empty());
}

#[test]
fn work_in_containers_shares_one_cargo_home_unless_configured() {
    let none = BTreeMap::new();
    assert_eq!(
        container_environment(&[Preset::Go, Preset::Cargo], &none),
        BTreeMap::from([(
            "CARGO_HOME".to_owned(),
            format!("{{cache.{CARGO_HOME_CACHE}}}")
        )])
    );
    assert!(!environment(&[Preset::Cargo], BTreeMap::new()).contains_key("CARGO_HOME"));
    let configured = BTreeMap::from([("CARGO_HOME".to_owned(), "/cargo".to_owned())]);
    assert!(container_environment(&[Preset::Cargo], &configured).is_empty());
}

#[test]
fn the_xcode_preset_keeps_its_files_in_a_shared_cache() {
    let root = tempfile::tempdir().unwrap();
    prepare_cache("xcode", root.path()).unwrap();
    assert!(fs::read_dir(root.path()).unwrap().next().is_none());
    let env = environment(&[Preset::Xcode], BTreeMap::new());
    assert_eq!(
        env["XCODE_XCCONFIG_FILE"],
        format!("{{cache.{XCODE_FILES_CACHE}}}/{}", xcode::XCCONFIG)
    );
    assert_eq!(
        env[crate::env::PATH_PREFIX],
        format!("{{cache.{XCODE_FILES_CACHE}}}/{}", xcode::BIN)
    );
}

#[test]
fn the_cargo_preset_runs_workspace_crates_through_its_wrappers() {
    let root = tempfile::tempdir().unwrap();
    prepare_cache(CARGO_CACHE, root.path()).unwrap();
    let env = environment(&[Preset::Cargo], BTreeMap::new());
    for (variable, wrapper) in [
        ("RUSTC_WORKSPACE_WRAPPER", cargo::WRAPPER),
        ("RUSTC_WRAPPER", cargo::CLIPPY_WRAPPER),
    ] {
        assert!(root.path().join(wrapper).is_file());
        assert_eq!(env[variable], format!("{{cache.{CARGO_CACHE}}}/{wrapper}"));
    }
    let own = BTreeMap::from([("RUSTC_WRAPPER".to_owned(), "sccache".to_owned())]);
    assert_eq!(
        environment(&[Preset::Cargo], own)["RUSTC_WRAPPER"],
        "sccache"
    );
}
