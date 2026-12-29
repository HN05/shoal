use crate::support;

use std::{fs, path::Path, process::Command};

fn install_programs(home: &Path, programs: &[&str]) {
    let bin = home.join("bin");
    for program in programs {
        let path = bin.join(program);
        support::install_test_script(&path, "#!/bin/sh\n");
    }
}

fn completion(home: &Path, shell: &str, words: &[&str]) -> Command {
    let mut command = support::cli(home);
    command
        .arg("--")
        .args(words)
        .env("SHOAL_COMPLETE", shell)
        .env("_CLAP_COMPLETE_INDEX", (words.len() - 1).to_string());
    command
}

/// zsh appends a description after a colon.
fn candidates(mut command: Command) -> Vec<String> {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| line.split(':').next().unwrap().to_owned())
        .collect()
}

fn generate(home: &Path, args: &[&str]) -> Vec<u8> {
    let output = support::cli(home).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
fn bash_completes_commands_and_flags_without_a_daemon() {
    let home = tempfile::tempdir().unwrap();
    install_programs(home.path(), &["codex"]);
    let script = home.path().join("completions.bash");
    fs::write(
        &script,
        generate(home.path(), &["shell", "completions", "bash"]),
    )
    .unwrap();
    let output = support::isolated(home.path(), "bash").args(["--noprofile", "--norc", "-c", r#"
source "$1"
COMP_TYPE=9
COMP_WORDS=(shoal start --agent co); COMP_CWORD=3; COMP_LINE='shoal start --agent co'; COMP_POINT=${#COMP_LINE}
_clap_complete_shoal "${COMP_WORDS[0]}" "${COMP_WORDS[COMP_CWORD]}" "${COMP_WORDS[COMP_CWORD-1]}"; printf '%s\n' "${COMPREPLY[@]}"
COMP_WORDS=(shoal open --a); COMP_CWORD=2; COMP_LINE='shoal open --a'; COMP_POINT=${#COMP_LINE}
_clap_complete_shoal "${COMP_WORDS[0]}" "${COMP_WORDS[COMP_CWORD]}" "${COMP_WORDS[COMP_CWORD-1]}"; printf '%s\n' "${COMPREPLY[@]}"
COMP_WORDS=(shoal open --app t); COMP_CWORD=3; COMP_LINE='shoal open --app t'; COMP_POINT=${#COMP_LINE}
_clap_complete_shoal "${COMP_WORDS[0]}" "${COMP_WORDS[COMP_CWORD]}" "${COMP_WORDS[COMP_CWORD-1]}"; printf '%s\n' "${COMPREPLY[@]}"
COMP_WORDS=(shoal restore --dis); COMP_CWORD=2; COMP_LINE='shoal restore --dis'; COMP_POINT=${#COMP_LINE}
_clap_complete_shoal "${COMP_WORDS[0]}" "${COMP_WORDS[COMP_CWORD]}" "${COMP_WORDS[COMP_CWORD-1]}"; printf '%s\n' "${COMPREPLY[@]}"
COMP_WORDS=(shoal start --permission push = p); COMP_CWORD=5; COMP_LINE='shoal start --permission push=p'; COMP_POINT=${#COMP_LINE}
_clap_complete_shoal shoal p =; printf '%s\n' "${COMPREPLY[@]}"
COMP_WORDS=(shoal view --space = 3 i); COMP_CWORD=5; COMP_LINE='shoal view --space=3 i'; COMP_POINT=${#COMP_LINE}
_clap_complete_shoal shoal i 3; printf '%s\n' "${COMPREPLY[@]}"
COMP_WORDS=(shoal view "'m[paused | mem"); COMP_CWORD=2; COMP_LINE="shoal view 'm[paused | mem"; COMP_POINT=${#COMP_LINE}
_clap_complete_shoal shoal 'm[paused | mem' view; printf '%s\n' "${COMPREPLY[@]}"
COMP_WORDS=(shoal view m/name,sta); COMP_CWORD=2; COMP_LINE='shoal view m/name,sta'; COMP_POINT=${#COMP_LINE}
_clap_complete_shoal shoal m/name,sta view; printf '%s\n' "${COMPREPLY[@]}"
# bash 3 keeps `m:onl` whole and still passes `onl` as the word to replace.
if ((BASH_VERSINFO[0] < 4)); then COMP_WORDS=(shoal view m:onl); COMP_CWORD=2; else COMP_WORDS=(shoal view m : onl); COMP_CWORD=4; fi
COMP_LINE='shoal view m:onl'; COMP_POINT=${#COMP_LINE}
_clap_complete_shoal shoal onl view; printf '%s\n' "${COMPREPLY[@]}"
"#, "completion-test"])
        .arg(&script).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = String::from_utf8(output.stdout).unwrap();
    // Readline replaces only what follows `push=`, and `--space=3` before a
    // word is one argument. It closes the quote after an only reply, which a
    // condition still open gets two of.
    for expected in [
        "codex",
        "--app",
        "t3",
        "--discard-agent",
        "propose",
        "i",
        "m[paused | memory/free",
        "m[paused | memory/free ",
        "m/name,state",
        "online",
    ] {
        assert!(
            output.lines().any(|line| line == expected),
            "missing {expected}: {output}"
        );
    }
    assert!(!home.path().join("state").exists());
}

#[test]
fn shell_init_registers_completions_for_bash_and_zsh() {
    let home = tempfile::tempdir().unwrap();
    let script = home.path().join("init.sh");
    fs::write(&script, generate(home.path(), &["shell", "init"])).unwrap();
    let bin = Path::new(support::shoal_binary()).parent().unwrap();
    for (shell, check) in [
        (
            "bash",
            "complete -p shoal | command grep -q _clap_complete_shoal",
        ),
        (
            "zsh",
            "[[ ${_comps[shoal]} == _clap_dynamic_completer_shoal ]] && (( $+functions[_clap_dynamic_completer_shoal] ))",
        ),
    ] {
        let output = support::isolated(home.path(), shell)
            .args(["-f", "-c", &format!("source \"$1\"; {check}"), "init-test"])
            .arg(&script)
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{shell}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn dynamic_completion_covers_nested_commands_flags_and_paths_without_daemon() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir_all(home.path().join(".config/shoal")).unwrap();
    fs::write(
        home.path().join(".config/shoal/config.toml"),
        "[commands]\nreview = ['tuicr']\n[agents.profiles.happy]\nenabled = true\n[agents.profiles.droid]\ncommand = ['droid']\n",
    )
    .unwrap();
    fs::create_dir_all(home.path().join(".config/shoal/modes")).unwrap();
    fs::write(
        home.path().join(".config/shoal/modes/triage.md"),
        "Label it.",
    )
    .unwrap();
    install_programs(home.path(), &["claude", "codex", "happy", "tuicr", "droid"]);
    for (words, expected) in [
        (vec!["shoal", "repo", "r"], "rm"),
        (vec!["shoal", "run", "rev"], "review"),
        (vec!["shoal", "send", "hello", "--w"], "--wake"),
        (vec!["shoal", "open", "--a"], "--app"),
        (vec!["shoal", "start", "--agent", "co"], "codex"),
        (vec!["shoal", "start", "--agent", "dro"], "droid"),
        (
            vec!["shoal", "start", "--agent", "happy-cl"],
            "happy-claude",
        ),
        (vec!["shoal", "start", "--mode", "tri"], "triage"),
        (vec!["shoal", "start", "--priority", "u"], "urgent"),
        (vec!["shoal", "set", "--priority", "u"], "urgent"),
        (vec!["shoal", "set", "--req"], "--request-name"),
    ] {
        for shell in ["bash", "zsh"] {
            let values = candidates(completion(home.path(), shell, &words));
            assert!(
                values.iter().any(|value| value == expected),
                "{shell} {words:?}: {values:?}"
            );
        }
    }
    assert!(!home.path().join("state").exists());
}

#[test]
fn start_completes_branches_of_the_current_repository() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    fs::create_dir(&repo).unwrap();
    let commit = [
        "-c",
        "user.name=Shoal Test",
        "-c",
        "user.email=shoal@example.invalid",
        "commit",
        "--allow-empty",
        "-m",
        "initial",
    ];
    for args in [
        &["init", "-b", "main"][..],
        &commit,
        &["branch", "feature/login"],
    ] {
        let git = support::isolated(&repo, "git").args(args).output().unwrap();
        assert!(git.status.success(), "{}", support::printed(&git));
    }
    let mut command = completion(home.path(), "bash", &["shoal", "start", "--branch", "feat"]);
    command.current_dir(&repo);
    assert_eq!(candidates(command), ["feature/login"]);
}

#[test]
fn agents_without_installed_executables_are_not_completed() {
    let home = tempfile::tempdir().unwrap();
    install_programs(home.path(), &["claude", "tuicr", "happy"]);
    fs::create_dir_all(home.path().join(".config/shoal")).unwrap();
    fs::write(
        home.path().join(".config/shoal/config.toml"),
        "[commands]\nreview = ['tuicr']\n[agents.profiles.droid]\ncommand = ['droid']\n[agents.profiles.claude-direct]\nbase = 'claude'\n[agents.profiles.droid-direct]\nbase = 'droid'\n",
    )
    .unwrap();
    // Only the fixture's bin, so agents installed on this machine stay out.
    let path = format!("{}:/usr/bin:/bin", home.path().join("bin").display());
    for (words, expected, missing) in [
        (vec!["shoal", "run", "c"], &[][..], &["claude", "codex"][..]),
        (vec!["shoal", "c"], &[], &["claude"]),
        (vec!["shoal", "start", "--agent", "r"], &[], &["review"]),
        (
            vec!["shoal", "start", "--agent", "c"],
            &["claude", "claude-direct"],
            &["codex"],
        ),
        (
            vec!["shoal", "start", "-a", "c"],
            &["claude", "claude-direct"],
            &["codex"],
        ),
        (
            vec!["shoal", "start", "--agent", "droid-"],
            &[],
            &["droid-direct"],
        ),
        (
            vec!["shoal", "start", "--agent", "happy-"],
            &[],
            &["happy-claude"],
        ),
    ] {
        for shell in ["bash", "zsh"] {
            let mut command = completion(home.path(), shell, &words);
            command.env("PATH", &path);
            let values = candidates(command);
            for value in expected {
                assert!(
                    values.contains(&value.to_string()),
                    "{shell} {words:?}: {values:?}"
                );
            }
            for value in missing {
                assert!(
                    !values.contains(&value.to_string()),
                    "{shell} {words:?}: {values:?}"
                );
            }
        }
    }
}

#[test]
fn agents_complete_only_when_enabled_and_installed() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config/shoal/config.toml");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    let path = format!("{}:/usr/bin:/bin", home.path().join("bin").display());
    let complete = |words: &[&str]| {
        let mut command = completion(home.path(), "bash", words);
        command.env("PATH", &path);
        candidates(command)
    };
    let agents = |prefix: &str| complete(&["shoal", "start", "--agent", prefix]);
    fs::write(&config, "[agents.profiles.happy]\nenabled = true\n").unwrap();
    install_programs(home.path(), &["happy"]);
    for words in [
        &["shoal", "start", "--agent", "happy-"][..],
        &["shoal", "run", "happy-"],
    ] {
        assert_eq!(complete(words), Vec::<String>::new(), "{words:?}");
    }
    install_programs(home.path(), &["claude"]);
    assert_eq!(agents("happy-"), ["happy-claude"]);
    assert_eq!(complete(&["shoal", "run", "happy-"]), Vec::<String>::new());
    assert_eq!(agents("cl"), ["claude"]);
    fs::write(&config, "[agents.profiles.claude]\nenabled = false\n").unwrap();
    assert_eq!(agents("happy-"), Vec::<String>::new());
    assert_eq!(agents("cl"), Vec::<String>::new());
}

#[test]
fn zsh_completion_function_invokes_current_binary() {
    let home = tempfile::tempdir().unwrap();
    let script = home.path().join("completion.zsh");
    fs::write(
        &script,
        generate(home.path(), &["shell", "completions", "zsh"]),
    )
    .unwrap();
    let output = support::isolated(home.path(), "zsh")
        .args([
            "-f",
            "-c",
            r#"
autoload -Uz compinit; compinit -D
source "$1"
zstyle -s ':completion::complete:shoal::' sort sort_order
[[ $sort_order == false ]] || exit 1
_describe() { print -rl -- "${(@P)3}"; }
words=(shoal repo r); CURRENT=3
_clap_dynamic_completer_shoal
words=(shoal repo rm --y); CURRENT=4
_clap_dynamic_completer_shoal
"#,
            "completion-test",
        ])
        .arg(script)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.lines().any(|line| line.starts_with("rm:")), "{text}");
    assert!(
        text.lines().any(|line| line.starts_with("--yes:")),
        "{text}"
    );
}

#[test]
fn command_listing_asks_the_daemon_and_starts_none() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir_all(home.path().join(".config/shoal")).unwrap();
    fs::write(
        home.path().join(".config/shoal/config.toml"),
        "[commands]\nglobal-only = ['true']\n",
    )
    .unwrap();
    let output = support::cli(home.path())
        .args(["--json", "run"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", support::printed(&output));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("daemon.sock"), "{stderr}");
    assert!(!home.path().join("state").exists());
}

#[test]
fn label_completion_and_counts_exclude_a_workspace_the_chat_cannot_read() {
    use support::fixture::{Base, home};
    let fixture = Base::start(home(), "", "app", &[]);
    let repo = fixture.repo.to_str().unwrap();
    fixture.started(&[repo, "--branch", "hidden", "--label", "team-private"]);
    let (mut agent, id) = fixture.run_chat(
        "planning",
        &[
            "--permission",
            "read_any_space=deny",
            "--label",
            "team-mobile",
            "--label",
            "team-mobile",
        ],
    );
    let token = fixture.chat_scope(&id);
    let mut scoped = fixture.command();
    scoped.env("SHOAL_SCOPE_TOKEN", &token);
    let visible = fixture.ok_from(&mut scoped, &["view", "labels"]);
    assert_eq!(visible["counts"]["team-mobile"]["space"], 1, "{visible}");
    assert!(visible["counts"]["team-private"].is_null(), "{visible}");
    let words = ["shoal", "set", "--add-label", "team-"];
    let lookup = || completion(fixture.root.path(), "zsh", &words);
    let mut command = lookup();
    command.env("SHOAL_SCOPE_TOKEN", &token);
    assert_eq!(candidates(command), ["team-mobile"]);
    let all = candidates(lookup());
    assert!(all.iter().any(|value| value == "team-private"), "{all:?}");
    fixture.end_chat_agent(&id);
    agent.wait().unwrap();
}

#[test]
fn named_entries_complete_only_for_a_caller_who_reads_their_space() {
    use support::fixture::{Base, home};
    let fixture = Base::start(home(), "", "app", &[]);
    let repo = fixture.repo.to_str().unwrap();
    fixture.started(&[repo, "--branch", "hidden"]);
    let file = fixture.root.path().join("plan.md");
    fs::write(&file, "secret plan").unwrap();
    fixture.ok(&["files", "add", file.to_str().unwrap(), "--space", "s1"]);
    let (mut agent, id) = fixture.run_chat("planning", &["--permission", "read_any_space=deny"]);
    let token = fixture.chat_scope(&id);
    let words = ["shoal", "view", "s1/files/"];
    for shell in ["bash", "zsh"] {
        let lookup = || completion(fixture.root.path(), shell, &words);
        assert_eq!(candidates(lookup()), ["s1/files/plan.md"], "{shell}");
        let mut scoped = lookup();
        scoped.env("SHOAL_SCOPE_TOKEN", &token);
        assert_eq!(candidates(scoped), Vec::<String>::new(), "{shell}");
    }
    // A schema reads no entity, so an unreadable space reads as a missing one.
    let schema = |path: &str| {
        let mut scoped = fixture.command();
        scoped.env("SHOAL_SCOPE_TOKEN", &token);
        let shown = fixture.ok_from(&mut scoped, &["view", path, "--schema"]);
        (shown.to_string())
            .replace(&format!("\"{path}\""), "PATH")
            .replace(&format!("\"{path}["), "PATH[")
    };
    assert_eq!(schema("s1"), schema("s99"));
    fixture.end_chat_agent(&id);
    agent.wait().unwrap();
}

#[test]
fn zsh_completes_a_quoted_condition_and_siblings() {
    let home = tempfile::tempdir().unwrap();
    let script = home.path().join("completion.zsh");
    fs::write(
        &script,
        generate(home.path(), &["shell", "completions", "zsh"]),
    )
    .unwrap();
    // zsh keeps the open quote in `words` and in QIPREFIX, not in PREFIX.
    let output = support::isolated(home.path(), "zsh")
        .args([
            "-f",
            "-c",
            r#"
autoload -Uz compinit; compinit -D
source "$1"
_describe() { print -r -- "${4-space}"; print -rl -- "${(@P)3}"; }
words=(shoal view "'m[paused | mem"); CURRENT=3; QIPREFIX="'"; PREFIX='m[paused | mem'
_clap_dynamic_completer_shoal
words=(shoal view 'm\[memory/free\<10Gi'); CURRENT=3; QIPREFIX=; PREFIX=
_clap_dynamic_completer_shoal
words=(shoal view m/name,sta --full); CURRENT=3
_clap_dynamic_completer_shoal
"#,
            "completion-test",
        ])
        .arg(script)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", support::printed(&output));
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = (text.lines())
        .map(|line| line.split(':').next().unwrap())
        .collect();
    assert_eq!(
        lines,
        [
            "-S",
            "m[paused | memory/free",
            "-S",
            "m[memory/free<10GiB",
            "space",
            "m/name,state"
        ]
    );
}

#[test]
fn a_schema_describes_an_empty_set_without_a_daemon_and_refuses_an_invalid_step() {
    let home = tempfile::tempdir().unwrap();
    let shown = generate(home.path(), &["view", "m:offline", "--schema", "--json"]);
    let shown: serde_json::Value = serde_json::from_slice(&shown).unwrap();
    let names = &shown["schemas"][0]["names"];
    assert_eq!(names["type"], "set", "{shown}");
    let property = (names["properties"].as_array().unwrap().iter())
        .find(|property| property["path"] == "/memory/free")
        .unwrap();
    assert_eq!(property["value"], "bytes");
    for (path, step, choice) in [
        ("m1/disc", "`disc`", "memory/free"),
        ("m1/name/s", "`s`", "`name`"),
        ("m1/memory/used", "`used`", "memory/free"),
        ("m1/ap", "approval request", "/s"),
        ("s:gone", "`gone`", ":done"),
        ("m//m", "hierarchy", "spaces"),
    ] {
        let refused = support::cli(home.path())
            .args(["view", path, "--schema"])
            .output()
            .unwrap();
        assert!(!refused.status.success(), "{path}");
        let message = String::from_utf8_lossy(&refused.stderr);
        assert!(message.contains(step), "{path}: {message}");
        assert!(message.contains(choice), "{path}: {message}");
    }
    assert!(!home.path().join("state").exists());
}

#[test]
fn a_schema_is_neither_picked_nor_kept_current() {
    let home = tempfile::tempdir().unwrap();
    for flag in ["--pick", "--live"] {
        let refused = support::cli(home.path())
            .args(["view", "m", "--schema", flag])
            .output()
            .unwrap();
        assert!(!refused.status.success(), "{flag}");
        let message = String::from_utf8_lossy(&refused.stderr);
        assert!(message.contains(flag), "{message}");
    }
}

#[test]
fn every_kind_of_item_is_described_without_a_daemon() {
    let home = tempfile::tempdir().unwrap();
    for (item, kind) in [
        ("m.", "machine"),
        ("s12", "space"),
        ("t2", "thread"),
        ("s3/t2", "thread"),
        ("t2/post1", "post"),
        ("review", "review"),
        ("s3/review1", "review"),
        ("ap4", "approval"),
        ("pr42", "pr"),
        ("ci7", "ci"),
    ] {
        let output = generate(home.path(), &["view", item, "--schema", "--json"]);
        let shown: serde_json::Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(shown["schemas"][0]["path"], item, "{shown}");
        assert_eq!(shown["schemas"][0]["kind"], kind, "{shown}");
    }
}
