use std::ffi::OsStr;

use super::*;

#[test]
fn rewrites_send_pushes_to_the_remotes_and_their_hosts_through_the_helper() {
    let urls = crate::git::RemoteUrls {
        fetch: vec![
            "git@forge:o/r.git".into(),
            "https://user@forge:3000/o/fork".into(),
            "/srv/mirror.git".into(),
        ],
        push: vec!["ssh://forge/o/r".into()],
        push_rewrites: Vec::new(),
    };
    let pushes = |value: &str| {
        (
            format!("url.shoal::{value}.pushInsteadOf"),
            value.to_owned(),
        )
    };
    assert_eq!(
        rewrites_of(&urls).unwrap(),
        [
            pushes("git@forge:o/r.git"),
            pushes("https://user@forge:3000/o/fork"),
            pushes("/srv/mirror.git"),
            pushes("git@forge:"),
            pushes("https://forge/"),
            pushes("ssh://git@forge/"),
            pushes("https://user@forge:3000/"),
            (
                "url.shoal::ssh://forge/o/r.insteadOf".to_owned(),
                "ssh://forge/o/r".to_owned()
            ),
        ]
    );
}

#[test]
fn a_push_rewrite_on_a_gated_host_is_restated_through_the_helper_one_character_longer() {
    let urls = crate::git::RemoteUrls {
        fetch: vec!["https://forge/o/r".into()],
        push: Vec::new(),
        push_rewrites: vec![
            ("git@forge:".into(), "https://forge/".into()),
            ("git@other:".into(), "https://other/".into()),
        ],
    };
    let rewrites = rewrites_of(&urls).unwrap();
    let restated = |host: &str| {
        let (base, prefix) = (
            format!("url.shoal::git@{host}:"),
            format!("https://{host}/"),
        );
        (rewrites.iter())
            .filter(|(key, value)| key.starts_with(&base) && value.starts_with(&prefix))
            .count()
    };
    // One for each printable ASCII character after the prefix.
    assert_eq!((restated("forge"), restated("other")), (94, 0));
    let slash = (
        "url.shoal::git@forge:/.pushInsteadOf".to_owned(),
        "https://forge//".to_owned(),
    );
    let letter = (
        "url.shoal::git@forge:o.pushInsteadOf".to_owned(),
        "https://forge/o".to_owned(),
    );
    assert!(rewrites.contains(&slash), "{rewrites:?}");
    assert!(rewrites.contains(&letter), "{rewrites:?}");
}

#[test]
fn a_push_url_that_starts_a_fetch_url_cannot_be_held() {
    // Git rewrites every URL that starts with an insteadOf value.
    for fetch in ["git@forge:o/r", "git@forge:o/r.git"] {
        let urls = crate::git::RemoteUrls {
            fetch: vec![fetch.into()],
            push: vec!["git@forge:o/r".into()],
            push_rewrites: Vec::new(),
        };
        assert!(rewrites_of(&urls).is_err(), "{fetch}");
    }
}

#[test]
fn rewrites_are_recognized_whatever_the_case_of_their_names() {
    assert!(is_rewrite(OsStr::new(
        "url.shoal::git@forge:o/r.git.pushInsteadOf"
    )));
    assert!(is_rewrite(OsStr::new(
        "URL.shoal::https://forge/o/r.INSTEADOF"
    )));
    assert!(!is_rewrite(OsStr::new("url.https://mirror/.insteadOf")));
    assert!(!is_rewrite(OsStr::new("user.name")));
}

#[test]
fn strip_drops_the_rewrites_and_renumbers_the_other_settings() {
    let mut command = tokio::process::Command::new("git");
    for (index, (key, value)) in [
        ("user.name", "Agent"),
        (
            "url.shoal::git@forge:o/r.git.pushInsteadOf",
            "git@forge:o/r.git",
        ),
        ("commit.gpgsign", "true"),
    ]
    .into_iter()
    .enumerate()
    {
        command
            .env(format!("GIT_CONFIG_KEY_{index}"), key)
            .env(format!("GIT_CONFIG_VALUE_{index}"), value);
    }
    command.env("GIT_CONFIG_COUNT", "3");

    strip(&mut command);

    let get = |name: &str| {
        command
            .as_std()
            .get_envs()
            .find(|(set, _)| *set == name)
            .and_then(|(_, value)| value.map(|value| value.to_string_lossy().into_owned()))
    };
    assert_eq!(get("GIT_CONFIG_COUNT").as_deref(), Some("2"));
    assert_eq!(get("GIT_CONFIG_KEY_0").as_deref(), Some("user.name"));
    assert_eq!(get("GIT_CONFIG_KEY_1").as_deref(), Some("commit.gpgsign"));
    assert_eq!(get("GIT_CONFIG_VALUE_1").as_deref(), Some("true"));
    assert_eq!(get("GIT_CONFIG_KEY_2"), None);
}

#[tokio::test]
async fn a_remote_added_after_the_rewrites_pushes_through_the_helper() {
    let root = tempfile::tempdir().unwrap();
    let repo = crate::test_support::repository(root.path(), "repo");
    let git = |args: &[&str]| crate::test_support::git(&repo, args);
    git(&["remote", "add", "origin", "https://forge.test/team/app.git"]);
    let rewrites = rewrites(&repo).await.unwrap();
    for (key, value) in &rewrites {
        git(&["config", "--add", key, value]);
    }
    git(&["remote", "add", "fork", "git@forge.test:someone/app.git"]);
    git(&[
        "remote",
        "add",
        "elsewhere",
        "https://other.test/team/app.git",
    ]);

    let pushed = |remote: &'static str| {
        let repo = repo.clone();
        async move { crate::git::remote_push_urls(&repo, remote).await.unwrap() }
    };
    assert_eq!(
        pushed("fork").await,
        ["shoal::git@forge.test:someone/app.git"]
    );
    assert_eq!(
        pushed("elsewhere").await,
        ["https://other.test/team/app.git"]
    );
}

#[tokio::test]
async fn a_push_rewrite_of_the_users_own_still_pushes_through_the_helper() {
    let root = tempfile::tempdir().unwrap();
    let repo = crate::test_support::repository(root.path(), "repo");
    let git = |args: &[&str]| crate::test_support::git(&repo, args);
    git(&["remote", "add", "origin", "https://forge.test/team/app.git"]);
    git(&[
        "config",
        "url.git@forge.test:.pushInsteadOf",
        "https://forge.test/",
    ]);
    let rewrites = rewrites(&repo).await.unwrap();
    for (key, value) in &rewrites {
        git(&["config", "--add", key, value]);
    }
    git(&[
        "remote",
        "add",
        "fork",
        "https://forge.test/someone/app.git",
    ]);

    let pushed = |remote: &'static str| {
        let repo = repo.clone();
        async move { crate::git::remote_push_urls(&repo, remote).await.unwrap() }
    };
    assert_eq!(
        pushed("origin").await,
        ["shoal::https://forge.test/team/app.git"]
    );
    assert_eq!(
        pushed("fork").await,
        ["shoal::git@forge.test:someone/app.git"]
    );
}

#[tokio::test]
async fn equally_long_push_rewrites_still_go_to_the_base_git_meets_first() {
    let root = tempfile::tempdir().unwrap();
    let repo = crate::test_support::repository(root.path(), "repo");
    let git = |args: &[&str]| crate::test_support::git(&repo, args);
    git(&["remote", "add", "origin", "https://forge.test/team/app.git"]);
    for (base, prefix) in [
        ("git@forge.test:", "https://forge.test/unused/"),
        ("ssh://git@forge.test/", "https://forge.test/"),
        ("git@forge.test:", "https://forge.test/"),
    ] {
        git(&[
            "config",
            "--add",
            &format!("url.{base}.pushInsteadOf"),
            prefix,
        ]);
    }
    let rewrites = rewrites(&repo).await.unwrap();
    for (key, value) in &rewrites {
        git(&["config", "--add", key, value]);
    }
    git(&[
        "remote",
        "add",
        "fork",
        "https://forge.test/someone/app.git",
    ]);

    let pushed = crate::git::remote_push_urls(&repo, "fork").await.unwrap();
    assert_eq!(pushed, ["shoal::git@forge.test:someone/app.git"]);
}
