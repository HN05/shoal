use std::{path::Path, process::Command};

use super::{init_script, python_search_path};

/// What `PYTHONPATH` holds after a shell that starts with `search` loads
/// the search path twice.
fn search_path_after(search: Option<&str>) -> String {
    let snippet = python_search_path(Path::new("/state dir"));
    let script = format!("{snippet}{snippet}printf %s \"$PYTHONPATH\"");
    let mut command = Command::new("sh");
    command.args(["-c", &script]).env_remove("PYTHONPATH");
    if let Some(search) = search {
        command.env("PYTHONPATH", search);
    }
    shoal_subprocess::checked_output("sh", command.output()).expect("the shell runs it")
}

#[test]
fn a_shell_imports_the_python_package_last_and_once() {
    assert_eq!(search_path_after(None), "/state dir/python");
    assert_eq!(search_path_after(Some("/a")), "/a:/state dir/python");
}

#[test]
fn an_agents_shell_loads_no_integration() {
    assert_eq!(init_script(true, Path::new("/state")), "");
    let script = init_script(false, Path::new("/state"));
    assert!(script.contains("/state/python"), "{script}");
}
