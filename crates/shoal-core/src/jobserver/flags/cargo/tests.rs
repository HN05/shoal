use super::*;

#[test]
fn env_and_shell_wrappers_preserve_cargo_descriptors() {
    let mut command = Command::new("/usr/bin/env");
    command.args([
        "--",
        "FOO=bar",
        "/bin/bash",
        "-lc",
        "exec env FOO=baz /usr/bin/cargo build",
    ]);
    assert!(runs_cargo(&command), "{command:?}");
}

#[test]
fn wrapper_option_values_are_not_programs() {
    let mut command = Command::new("env");
    command.args([
        "-C",
        "cargo",
        "--unset=NAME",
        "bash",
        "-o",
        "noclobber",
        "-c",
        "python3 build.py",
    ]);
    assert!(!runs_cargo(&command), "{command:?}");
}

#[test]
fn shell_options_with_arguments_and_combined_flags_find_cargo() {
    let mut command = Command::new("bash");
    command.args(["-o", "pipefail", "-ce", "env -u NAME cargo build"]);
    assert!(runs_cargo(&command), "{command:?}");
}
