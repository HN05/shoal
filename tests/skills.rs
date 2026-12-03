mod support;

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use support::printed;

fn cli(home: &Path) -> Command {
    let mut command = support::cli(home);
    command
        .env("XDG_CONFIG_HOME", home.join(".config"))
        // Printing the skill must not depend on socket path length or daemon setup.
        .env("SHOAL_STATE_DIR", home.join("x".repeat(150)));
    command
}

const SKILL: &[u8] = include_bytes!("../crates/shoal-cli/src/cli/commands/skill/shoal.md");

fn success(output: Output) -> Vec<u8> {
    assert!(output.status.success(), "{}", printed(&output));
    output.stdout
}

#[test]
fn installed_binary_runs_from_a_deleted_cwd() {
    let home = support::home::Home::new();
    let bin = home.path().join("bin");
    fs::create_dir(&bin).unwrap();
    support::copy_shoal_binary(&bin.join("shoal"));
    for args in [vec!["--json", "status"], vec!["skill"]] {
        let deleted = home.path().join("deleted");
        fs::create_dir(&deleted).unwrap();
        let output = support::isolated(home.path(), "bash")
            .args([
                "--noprofile",
                "--norc",
                "-c",
                "cd -- \"$1\" && rmdir -- \"$1\" || exit; shift; exec \"$@\"",
                "deleted-cwd-test",
            ])
            .arg(&deleted)
            .arg(bin.join("shoal"))
            .args(&args)
            .output()
            .unwrap();
        assert!(output.stderr.is_empty(), "{}", printed(&output));
        if args.contains(&"status") {
            // No daemon runs in this home, which status reports without failing to start.
            assert_eq!(output.status.code(), Some(1));
            let status: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(status["running"], false);
        } else {
            assert_eq!(success(output), SKILL);
        }
    }
    assert!(!home.path().join("state").exists());
}

#[test]
fn skill_prints_without_daemon_or_repository_and_writes_nothing() {
    let home = tempfile::tempdir().unwrap();
    // A skill directory a command could once have refreshed stays as it is.
    fs::create_dir_all(home.path().join(".agents/skills")).unwrap();
    assert_eq!(
        success(cli(home.path()).arg("skill").output().unwrap()),
        SKILL
    );
    let exported: serde_json::Value = serde_json::from_slice(&success(
        cli(home.path()).args(["--json", "skill"]).output().unwrap(),
    ))
    .unwrap();
    assert_eq!(exported["name"], "shoal");
    assert_eq!(exported["skill"].as_str().unwrap().as_bytes(), SKILL);
    let scoped = cli(home.path())
        .env("SHOAL_SCOPE_TOKEN", "scoped")
        .arg("skill")
        .output()
        .unwrap();
    assert_eq!(success(scoped), SKILL);
    let skills = fs::read_dir(home.path().join(".agents/skills")).unwrap();
    assert_eq!(skills.count(), 0);
}
