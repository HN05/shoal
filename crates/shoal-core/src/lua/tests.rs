use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use mlua::{Function, Lua, Table};

use super::{WRITTEN, install, package_path, runtime};

/// The library's sources, found at run time, as CI moves the built tests.
fn source() -> PathBuf {
    let package = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    PathBuf::from(package).join("src/lua")
}

/// The `.lua` files below `directory`, by their paths there.
fn modules(directory: &Path, below: &Path, found: &mut BTreeSet<String>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            modules(&path, below, found);
        } else if path.extension().is_some_and(|extension| extension == "lua") {
            let relative = path.strip_prefix(below).unwrap();
            found.insert(relative.to_string_lossy().into_owned());
        }
    }
}

#[test]
fn the_release_embeds_every_written_module() {
    let mut found = BTreeSet::new();
    modules(&source().join("shoal"), &source(), &mut found);
    let embedded: BTreeSet<String> = WRITTEN.iter().map(|(file, _)| (*file).to_owned()).collect();
    assert_eq!(embedded, found);
}

fn state_with_path(path: &str) -> Lua {
    let lua = Lua::new();
    let package: Table = lua.globals().get("package").unwrap();
    package.set("path", path).unwrap();
    lua
}

#[test]
fn the_installed_runtime_loads_without_a_host() {
    let state = tempfile::tempdir().unwrap();

    let installed = install(state.path()).unwrap();

    assert_eq!(installed, runtime(state.path()));
    assert!(
        installed.ends_with(env!("CARGO_PKG_VERSION")),
        "{}",
        installed.display()
    );
    let lua = state_with_path(&package_path(&installed));
    let owner: String = lua
        .load("local shoal = require('shoal'); return shoal.selectors.parse('s12/t3').owner")
        .eval()
        .unwrap();
    assert_eq!(owner, "s12");
}

#[test]
fn installing_removes_the_runtimes_of_other_releases() {
    let state = tempfile::tempdir().unwrap();
    let older = state.path().join("lua/0.0.1/lua/shoal");
    fs::create_dir_all(&older).unwrap();
    fs::write(older.join("init.lua"), "return {}").unwrap();

    let installed = install(state.path()).unwrap();

    assert!(
        !state.path().join("lua/0.0.1").exists(),
        "another release's runtime stays"
    );
    assert!(installed.join("lua/shoal/init.lua").is_file());
}

/// Run each test of the Lua file `tests/<name>.lua`, a table of functions,
/// each in a state of its own over the installed library; the failures.
fn run(name: &str) -> Vec<String> {
    let state = tempfile::tempdir().unwrap();
    let installed = install(state.path()).unwrap();
    let tests = source().join("tests");
    let path = format!("{};{}/?.lua", package_path(&installed), tests.display());
    let script = fs::read_to_string(tests.join(format!("{name}.lua"))).unwrap();
    let load = |lua: &Lua| -> Table { lua.load(script.as_str()).set_name(name).eval().unwrap() };
    let probe = state_with_path(&path);
    let mut names: Vec<String> = load(&probe)
        .pairs::<String, Function>()
        .map(|pair| pair.unwrap().0)
        .collect();
    names.sort();
    assert!(!names.is_empty(), "{name}.lua has no tests");
    let mut failures = Vec::new();
    for test in names {
        let lua = state_with_path(&path);
        let function: Function = load(&lua).get(test.as_str()).unwrap();
        let protected: Function = lua
            .load("return function(test) return xpcall(test, tostring) end")
            .eval()
            .unwrap();
        let (ok, message): (bool, Option<String>) = protected.call(function).unwrap();
        if !ok {
            failures.push(format!("{test}: {}", message.unwrap_or_default()));
        }
    }
    failures
}

#[test]
fn calls_through_callbacks_and_coroutines() {
    let failures = run("calls");
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn selectors_parse_and_resolve() {
    let failures = run("selectors");
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn subscriptions_and_events_share_one_subscription() {
    let failures = run("subscriptions");
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn setup_configures_the_default_client() {
    let failures = run("setup");
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn actions_use_the_hosts_ui() {
    let failures = run("actions");
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn the_stream_transport_frames_a_session() {
    let failures = run("stream");
    assert!(failures.is_empty(), "{failures:#?}");
}
