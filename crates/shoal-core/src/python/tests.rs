use std::{collections::BTreeMap, ffi::OsStr, fs, path::Path};

use super::{CommandModules, RELEASE, RPC, directory, install, package, plan, search_path};

const COMMANDS: [(&str, &str); 2] = [
    ("__init__.py", "from . import ci\n"),
    ("ci.py", "def ls(): ...\n"),
];

fn commands() -> CommandModules {
    let modules = COMMANDS.map(|(path, text)| (path.to_owned(), text.to_owned()));
    CommandModules::new(BTreeMap::from(modules))
}

#[test]
fn installing_writes_each_file_and_the_release() {
    let state = tempfile::tempdir().expect("a state directory");
    install(state.path(), &commands()).expect("install");
    let package = package(state.path());
    for (file, text) in COMMANDS.iter().chain(RPC).chain([&RELEASE]) {
        let written = fs::read_to_string(package.join(file)).expect("an installed file");
        assert_eq!(written, *text, "{file}");
    }
    let commands = commands();
    let again = plan(&package, &commands).expect("a plan");
    assert!(
        again.is_empty(),
        "an installed package needs nothing: {again:?}"
    );
}

#[test]
fn installing_replaces_a_changed_file_and_removes_another_releases_module() {
    let state = tempfile::tempdir().expect("a state directory");
    install(state.path(), &commands()).expect("install");
    let package = package(state.path());
    let (changed, text) = COMMANDS[0];
    fs::write(package.join(changed), "changed").expect("change a file");
    let (broken, broken_text) = RPC[0];
    fs::write(package.join(broken), [0xff, 0xfe]).expect("break a file's encoding");
    fs::write(package.join("gone.py"), "").expect("another release's module");
    let cache = package.join("__pycache__/gone.cpython-39.pyc");
    fs::create_dir_all(cache.parent().expect("a cache directory")).expect("a cache");
    fs::write(&cache, "").expect("a cached module");
    install(state.path(), &commands()).expect("install again");
    assert_eq!(
        fs::read_to_string(package.join(changed)).expect("the file"),
        text
    );
    assert_eq!(
        fs::read_to_string(package.join(broken)).expect("the repaired file"),
        broken_text
    );
    assert!(
        !package.join("gone.py").exists(),
        "another release's module stays"
    );
    assert!(cache.exists(), "Python's cache goes");
}

#[test]
fn the_search_path_names_the_package_last_and_once() {
    let state = Path::new("/state");
    let python = directory(state).into_os_string();
    assert_eq!(search_path(None, state), python);
    assert_eq!(search_path(Some(OsStr::new("")), state), python);
    let mut after = std::ffi::OsString::from("/a:/b:");
    after.push(&python);
    assert_eq!(search_path(Some(OsStr::new("/a:/b")), state), after);
    assert_eq!(search_path(Some(&after), state), after);
}
