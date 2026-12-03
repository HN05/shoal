use crate::support;

use std::{fs, os::unix::process::CommandExt};

#[test]
fn shell_recovers_after_cleanup_without_losing_command_status() {
    let root = tempfile::tempdir().unwrap();
    let integration = root.path().join("init.sh");
    // An agent's shell inherits JSON output, which the integration ignores.
    let output = support::cli(root.path())
        .args(["shell", "init"])
        .env("SHOAL_OUTPUT", "json")
        .output()
        .unwrap();
    assert!(output.status.success());
    fs::write(&integration, output.stdout).unwrap();
    let stub = root.path().join("bin/shoal");
    support::install_test_script(
        &stub,
        r#"#!/bin/sh
case "$1" in
  cleanup) rm -rf -- "$REMOVED"; exit 7 ;;
  stale)
    printf '%s\n' "$REMOVED" > "$SHOAL_SHELL_DIRECTIVE"
    rm -rf -- "$REMOVED"
    exit 7 ;;
  *) exec "$TEST_SHOAL" "$@" ;;
esac
"#,
    );

    for shell in ["bash", "zsh"] {
        let output = support::isolated(root.path(), shell)
            .args([
                "-f",
                "-c",
                r#"
set -eu
old_prompt() { :; }
if [ -n "${ZSH_VERSION-}" ]; then
  precmd_functions=(old_prompt)
else
  PROMPT_COMMAND='old_prompt'
fi
. "$INTEGRATION"
. "$INTEGRATION"
if [ -n "${ZSH_VERSION-}" ]; then
  test "${precmd_functions[*]}" = '_shoal_recover_directory old_prompt'
else
  test "$PROMPT_COMMAND" = '_shoal_recover_directory; old_prompt'
  PROMPT_COMMAND=(old_prompt 'old_prompt second')
  . "$INTEGRATION"
  test "${#PROMPT_COMMAND[@]}" -eq 3
  test "${PROMPT_COMMAND[2]}" = 'old_prompt second'
fi
# Literal paths must never become shell code, including after deletion.
parent="$HOME/repo \$(touch injected) 'quoted'"
mkdir -p "$parent"
export REMOVED="$parent/workspace"
mkdir -p "$REMOVED/nested"
cd "$REMOVED/nested"
if shoal cleanup; then exit 1; else test "$?" -eq 7; fi
test "$PWD" = "$parent"
test ! -e "$HOME/injected"
# start --agent may record a destination that cleanup removes before return.
mkdir -p "$REMOVED"
cd "$HOME"
if shoal stale; then exit 1; else test "$?" -eq 7; fi
test "$PWD" = "$parent"
# Cleanup can finish after the wrapper returns; the next prompt recovers too.
mkdir -p "$REMOVED/nested"
cd "$REMOVED/nested"
rm -rf -- "$REMOVED"
if (exit 9); then exit 1; else
  if _shoal_recover_directory; then exit 1; else test "$?" -eq 9; fi
fi
test "$PWD" = "$parent"
# An existing current directory is left alone.
mkdir -p "$REMOVED"
cd "$REMOVED"
_shoal_recover_directory
test "$PWD" = "$REMOVED"
# Scoped shells cannot escape their removed workspace.
export SHOAL_SCOPE_TOKEN=test-scope
rm -rf -- "$REMOVED"
_shoal_recover_directory
test "$PWD" = "$REMOVED"
if command shoal shell recover -- "$REMOVED"; then exit 1; fi
unset SHOAL_SCOPE_TOKEN
_shoal_recover_directory
test "$PWD" = "$parent"
printf 'recovery-ok\n'
"#,
            ])
            .env("INTEGRATION", &integration)
            .env("TEST_SHOAL", support::shoal_binary())
            .env("SHOAL_OUTPUT", "json")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{shell}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).ends_with("recovery-ok\n"));
    }
    assert!(!root.path().join("state").exists());
}

#[test]
fn a_scoped_shell_loads_no_integration() {
    let root = tempfile::tempdir().unwrap();
    let output = support::cli(root.path())
        .args(["shell", "init"])
        .env("SHOAL_SCOPE_TOKEN", "test-scope")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "",
        "an agent's shell must not define the shoal function"
    );
}

#[test]
fn tab_shell_enters_the_workspace_its_worker_wrote_once() {
    let root = tempfile::tempdir().unwrap();
    let integration = root.path().join("init.sh");
    let output = support::cli(root.path())
        .args(["shell", "init"])
        .output()
        .unwrap();
    assert!(output.status.success());
    fs::write(&integration, output.stdout).unwrap();

    for shell in ["bash", "zsh"] {
        let output = support::isolated(root.path(), shell)
            .args([
                "-f",
                "-c",
                r#"
set -eu
. "$INTEGRATION"
workspace="$HOME/workspace \$(touch injected)"
mkdir -p "$workspace" "$HOME/elsewhere"
cd "$HOME"
# Herdr exports the file before the worker has written anything.
export SHOAL_SHELL_DIRECTIVE="$HOME/directive"
: > "$SHOAL_SHELL_DIRECTIVE"
_shoal_recover_directory
test "$PWD" = "$HOME"
test -e "$HOME/directive"
# The worker's agent exits; the next prompt enters its workspace once.
printf '%s\n' "$workspace" > "$SHOAL_SHELL_DIRECTIVE"
if (exit 9); then exit 1; else
  if _shoal_recover_directory; then exit 1; else test "$?" -eq 9; fi
fi
test "$PWD" = "$workspace"
test ! -e "$HOME/directive"
test -z "${SHOAL_SHELL_DIRECTIVE+x}"
test ! -e "$HOME/injected"
cd "$HOME/elsewhere"
_shoal_recover_directory
test "$PWD" = "$HOME/elsewhere"
# A workspace removed before the prompt leaves for its surviving parent.
export SHOAL_SHELL_DIRECTIVE="$HOME/directive"
printf '%s\n' "$HOME/repo/removed" > "$SHOAL_SHELL_DIRECTIVE"
mkdir -p "$HOME/repo"
_shoal_recover_directory
test "$PWD" = "$HOME/repo"
printf 'tab-ok\n'
"#,
            ])
            .env("INTEGRATION", &integration)
            .env(
                "PATH",
                format!(
                    "{}:/usr/bin:/bin",
                    std::path::Path::new(support::shoal_binary())
                        .parent()
                        .unwrap()
                        .display()
                ),
            )
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{shell}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).ends_with("tab-ok\n"));
    }
}

#[test]
fn interactive_prompt_recovers_cleanup_that_finishes_after_command_return() {
    let root = tempfile::tempdir().unwrap();
    let integration = root.path().join("init.sh");
    let output = support::cli(root.path())
        .args(["shell", "init"])
        .output()
        .unwrap();
    assert!(output.status.success());
    fs::write(&integration, output.stdout).unwrap();
    let bin = std::path::Path::new(support::shoal_binary())
        .parent()
        .unwrap();
    for shell in ["bash", "zsh"] {
        let mut command = support::isolated(root.path(), shell);
        command
            .args(["-f", "-i"])
            .env("INTEGRATION", &integration)
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()));
        // An interactive shell with a controlling terminal stops itself while
        // its process group is in the background, as each nextest test is. A
        // session of its own has no controlling terminal.
        // SAFETY: setsid is async-signal-safe and touches no parent state.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let output = support::run::output_with_input(
            &mut command,
            br#"
old_prompt() { printf 'hook-status:%s\n' "$?"; }
if [ -n "${ZSH_VERSION-}" ]; then precmd_functions=(old_prompt); else PROMPT_COMMAND=old_prompt; fi
. "$INTEGRATION"
mkdir -p "$HOME/workspace/nested"
cd "$HOME/workspace/nested"
rm -rf -- "$HOME/workspace"; (exit 7)
if [ "$PWD" = "$HOME" ]; then printf 'prompt-recovered\n'; fi
exit
"#,
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success()
                && stdout.contains("hook-status:7\n")
                && stdout.contains("prompt-recovered\n"),
            "{shell}: {stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert!(!root.path().join("state").exists());
}

#[test]
fn zsh_navigation_refreshes_the_line_editor_prompt() {
    let root = tempfile::tempdir().unwrap();
    let integration = root.path().join("init.sh");
    let output = support::cli(root.path())
        .args(["shell", "init"])
        .output()
        .unwrap();
    assert!(output.status.success());
    fs::write(&integration, output.stdout).unwrap();

    let destination = root.path().join("workspace");
    fs::create_dir(&destination).unwrap();
    let stub = root.path().join("bin/shoal");
    support::install_test_script(
        &stub,
        r#"#!/bin/sh
if [ "$1" = completions ]; then
  exec "$TEST_SHOAL" "$@"
fi
printf '%s\n' "$HOME/workspace" > "$SHOAL_SHELL_DIRECTIVE"
"#,
    );

    let output = support::isolated(root.path(), "zsh")
        .args(["-f", "-c"])
        .arg(
            r#"
set -eu
zle() {
  if [ "$1" = reset-prompt ]; then
    : > "$HOME/prompt-reset"
  fi
}
. "$INTEGRATION"
shoal cd
test "$PWD" = "$HOME/workspace"
test -f "$HOME/prompt-reset"
"#,
        )
        .env("INTEGRATION", &integration)
        .env("TEST_SHOAL", support::shoal_binary())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
