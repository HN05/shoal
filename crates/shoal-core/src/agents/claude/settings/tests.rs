use serde_json::json;

use super::*;

const URL: &str = "http://127.0.0.1:4000";

fn args(args: &[&str]) -> Vec<OsString> {
    args.iter().map(Into::into).collect()
}

/// The settings of the one `--settings` `merged` leaves, a private file,
/// parsed.
fn settings(merged: &[OsString]) -> Value {
    use std::os::unix::fs::PermissionsExt;
    let at = merged.iter().position(|arg| arg == "--settings").unwrap();
    assert_eq!(
        merged.iter().filter(|arg| *arg == "--settings").count(),
        1,
        "{merged:?}"
    );
    let path = std::path::Path::new(&merged[at + 1]);
    let mode = std::fs::metadata(path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600, "{}", path.display());
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// `merge` for an agent in `directory`, with its private files in `private`.
fn merge_in(args: &mut Vec<OsString>, directory: &Path, private: &Path) -> Result<()> {
    merge_with(args, directory, private, (false, &Default::default()))
}

/// `merge` for an agent in `directory`, with its private files in `private`,
/// behind a proxy that `replaces_credentials` or not, running with
/// `configured` alone.
fn merge_with(
    args: &mut Vec<OsString>,
    directory: &Path,
    private: &Path,
    (replaces_credentials, configured): (bool, &std::collections::BTreeMap<String, OsString>),
) -> Result<()> {
    let routing = crate::agents::Routing {
        url: URL,
        directory,
        private,
        replaces_credentials,
    };
    let environment = AgentEnvironment {
        home: directory,
        configured,
        inherited: &crate::env::Environment::default(),
        removed: &Default::default(),
    };
    merge(args, &routing, &environment)
}

#[test]
fn a_users_settings_join_shoals_and_the_proxy_url_wins() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("mine.json"),
        r#"{"env":{"ANTHROPIC_BASE_URL":"http://elsewhere","FOO":"bar"},"model":"opus"}"#,
    )
    .unwrap();
    let shoal = json!({
        "hooks": {"Stop": [{"hooks": [{"command": "shoal"}]}]},
        "env": {"ANTHROPIC_BASE_URL": URL},
    })
    .to_string();
    let user = json!({
        "hooks": {"Stop": [{"hooks": [{"command": "mine"}]}]},
        "permissions": {"allow": ["Bash(ls)"]},
    })
    .to_string();
    // A forwarded `--settings` after Shoal's, in either form, and a file.
    for (forwarded, file) in [(vec!["--settings", user.as_str()], false), (vec![], true)] {
        let mut given = args(&["claude", "--settings", &shoal, "--continue"]);
        given.extend(forwarded.iter().map(Into::into));
        if file {
            given.push("--settings=mine.json".into());
        }
        given.extend(args(&["--", "--settings", "prompt"]));
        merge_in(&mut given, directory.path(), directory.path()).unwrap();
        let merged = &given[..given.iter().position(|arg| arg == "--").unwrap()];
        let settings = settings(merged);
        assert_eq!(settings["env"]["ANTHROPIC_BASE_URL"], URL, "{settings}");
        assert_eq!(merged[..2], args(&["claude", "--settings"])[..]);
        assert_eq!(merged[3], "--continue");
        if file {
            assert_eq!(settings["env"]["FOO"], "bar");
            assert_eq!(settings["model"], "opus");
        } else {
            // Both hooks of the event run, Shoal's first.
            let stop = &settings["hooks"]["Stop"];
            assert_eq!(stop[0]["hooks"][0]["command"], "shoal");
            assert_eq!(stop[1]["hooks"][0]["command"], "mine");
            assert_eq!(settings["permissions"]["allow"][0], "Bash(ls)");
        }
        // The prompt after `--` is left alone.
        let end = given.iter().position(|arg| arg == "--").unwrap();
        assert_eq!(given[end..], args(&["--", "--settings", "prompt"])[..]);
    }
}

#[test]
fn settings_that_cannot_be_read_fail_the_launch() {
    let directory = tempfile::tempdir().unwrap();
    for (value, message) in [
        ("missing.json", "read Claude settings"),
        ("{not json", "parse Claude settings"),
        (r#"{"env":false}"#, "env is not a JSON object"),
        ("{}", ""),
    ] {
        let mut given = args(&["claude", "--settings", "{}", "--settings", value]);
        let result = merge_in(&mut given, directory.path(), directory.path());
        match message {
            "" => assert_eq!(settings(&given)["env"]["ANTHROPIC_BASE_URL"], URL),
            message => {
                let error = format!("{:#}", result.unwrap_err());
                assert!(error.contains(message), "{value}: {error}");
            }
        }
    }
}

#[test]
fn a_private_settings_files_credentials_stay_off_the_command_line() {
    let directory = tempfile::tempdir().unwrap();
    let private = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("private.json"),
        r#"{"env":{"ANTHROPIC_AUTH_TOKEN":"sk-secret"}}"#,
    )
    .unwrap();
    let mut given = args(&["claude", "--settings", "{}", "--settings", "private.json"]);
    merge_in(&mut given, directory.path(), private.path()).unwrap();
    assert!(
        given
            .iter()
            .all(|arg| !arg.to_string_lossy().contains("sk-secret")),
        "{given:?}"
    );
    // The token still reaches Claude Code, from a file only the user reads.
    assert_eq!(settings(&given)["env"]["ANTHROPIC_AUTH_TOKEN"], "sk-secret");
    assert!(Path::new(&given[2]).starts_with(private.path()));
}

#[test]
fn a_proxy_that_replaces_credentials_gives_a_placeholder_token() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    let token = |given: &[&str], configured: &[(&str, &str)]| {
        let configured = (configured.iter())
            .map(|(name, value)| ((*name).to_owned(), OsString::from(value)))
            .collect();
        let mut given = args(given);
        merge_with(&mut given, path, path, (true, &configured)).unwrap();
        settings(&given)["env"]["ANTHROPIC_AUTH_TOKEN"].clone()
    };
    assert_eq!(
        token(&["claude", "--settings", "{}"], &[]),
        PLACEHOLDER_TOKEN
    );
    // A credential of the launch's own, in its environment or settings.
    let key = [("ANTHROPIC_API_KEY", "sk-mine")];
    assert_eq!(token(&["claude", "--settings", "{}"], &key), Value::Null);
    let own = r#"{"env":{"ANTHROPIC_AUTH_TOKEN":"mine"}}"#;
    assert_eq!(token(&["claude", "--settings", own], &[]), "mine");
    // Settings that clear the environment's key leave the launch without one.
    let cleared = r#"{"env":{"ANTHROPIC_API_KEY":""}}"#;
    let placed = token(&["claude", "--settings", cleared], &key);
    assert_eq!(placed, PLACEHOLDER_TOKEN);
}

#[test]
fn higher_settings_that_clear_a_users_token_get_the_placeholder() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    let user = path.join(".claude");
    std::fs::create_dir_all(&user).unwrap();
    let token = r#"{"env":{"ANTHROPIC_AUTH_TOKEN":"user-token"}}"#;
    std::fs::write(user.join("settings.json"), token).unwrap();
    let cleared = r#"{"env":{"ANTHROPIC_AUTH_TOKEN":""}}"#;
    let mut given = args(&["claude", "--settings", cleared]);
    merge_with(&mut given, path, path, (true, &Default::default())).unwrap();
    assert_eq!(
        settings(&given)["env"]["ANTHROPIC_AUTH_TOKEN"],
        PLACEHOLDER_TOKEN
    );
}

#[test]
fn a_proxy_that_keeps_credentials_gives_no_token() {
    let directory = tempfile::tempdir().unwrap();
    let mut given = args(&["claude", "--settings", "{}"]);
    merge_in(&mut given, directory.path(), directory.path()).unwrap();
    assert_eq!(settings(&given)["env"]["ANTHROPIC_AUTH_TOKEN"], Value::Null);
}

#[test]
fn an_inherited_credential_the_launch_removes_still_gets_the_placeholder() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    let routing = crate::agents::Routing {
        url: URL,
        directory: path,
        private: path,
        replaces_credentials: true,
    };
    let removed = std::collections::BTreeSet::from(["ANTHROPIC_API_KEY".to_owned()]);
    let environment = AgentEnvironment {
        home: path,
        configured: &Default::default(),
        inherited: &crate::env::Environment::from_iter([("ANTHROPIC_API_KEY", "sk-inherited")]),
        removed: &removed,
    };
    let mut given = args(&["claude", "--settings", "{}"]);
    merge(&mut given, &routing, &environment).unwrap();
    assert_eq!(
        settings(&given)["env"]["ANTHROPIC_AUTH_TOKEN"],
        PLACEHOLDER_TOKEN
    );
}
