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
fn a_push_rewrite_on_a_gated_host_is_outdone_one_character_longer() {
    let urls = crate::git::RemoteUrls {
        fetch: vec!["https://forge/o/r".into()],
        push: Vec::new(),
        push_rewrites: vec![
            ("git@forge:".into(), "https://forge/team/".into()),
            ("git@other:".into(), "https://other/".into()),
        ],
    };
    let rewrites = rewrites_of(&urls).unwrap();
    let outdone = |prefix: &str| {
        (rewrites.iter())
            .filter(|(_, value)| value.len() == prefix.len() + 1 && value.starts_with(prefix))
            .count()
    };
    // One for each printable ASCII character after the prefix.
    assert_eq!(
        (outdone("https://forge/team/"), outdone("https://other/")),
        (94, 0)
    );
    let letter = (
        "url.shoal::https://forge/team/x.pushInsteadOf".to_owned(),
        "https://forge/team/x".to_owned(),
    );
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

/// Where a push to `remote` of `repo` goes: with `rewrites` in its Git
/// environment, as the agent pushes, or without, as the helper pushes.
fn push_urls(repo: &std::path::Path, rewrites: &[(String, String)], remote: &str) -> Vec<String> {
    let mut command = std::process::Command::new(crate::git::PROGRAM);
    command
        .current_dir(repo)
        .args(["remote", "get-url", "--push", "--all", remote])
        .env("GIT_CONFIG_COUNT", rewrites.len().to_string());
    for (index, (key, value)) in rewrites.iter().enumerate() {
        command
            .env(format!("GIT_CONFIG_KEY_{index}"), key)
            .env(format!("GIT_CONFIG_VALUE_{index}"), value);
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A repository with `origin` at `https://forge.test/team/app.git` and the
/// push rewrites `user` configures, and the agent's rewrites for it.
async fn gated(
    root: &std::path::Path,
    user: &[(&str, &str)],
) -> (std::path::PathBuf, Vec<(String, String)>) {
    let repo = crate::test_support::repository(root, "repo");
    let git = |args: &[&str]| crate::test_support::git(&repo, args);
    git(&["remote", "add", "origin", "https://forge.test/team/app.git"]);
    for (base, prefix) in user {
        git(&[
            "config",
            "--add",
            &format!("url.{base}.pushInsteadOf"),
            prefix,
        ]);
    }
    let rewrites = rewrites(&repo).await.unwrap();
    (repo, rewrites)
}

#[tokio::test]
async fn a_remote_added_after_the_rewrites_pushes_through_the_helper() {
    let root = tempfile::tempdir().unwrap();
    let (repo, rewrites) = gated(root.path(), &[]).await;
    let git = |args: &[&str]| crate::test_support::git(&repo, args);
    git(&["remote", "add", "fork", "git@forge.test:someone/app.git"]);
    git(&[
        "remote",
        "add",
        "elsewhere",
        "https://other.test/team/app.git",
    ]);

    assert_eq!(
        push_urls(&repo, &rewrites, "fork"),
        ["shoal::git@forge.test:someone/app.git"]
    );
    assert_eq!(
        push_urls(&repo, &rewrites, "elsewhere"),
        ["https://other.test/team/app.git"]
    );
}

#[tokio::test]
async fn a_push_rewrite_of_the_users_own_applies_once_after_the_helper() {
    let root = tempfile::tempdir().unwrap();
    let user = [
        ("git@forge.test:", "https://forge.test/"),
        ("mirror.test:", "git@forge.test:"),
    ];
    let (repo, rewrites) = gated(root.path(), &user).await;
    let git = |args: &[&str]| crate::test_support::git(&repo, args);
    git(&[
        "remote",
        "add",
        "fork",
        "https://forge.test/someone/app.git",
    ]);

    for remote in ["origin", "fork"] {
        let original = git(&["config", &format!("remote.{remote}.url")]);
        let original = original.trim();
        assert_eq!(
            push_urls(&repo, &rewrites, remote),
            [format!("shoal::{original}")]
        );
    }
    // The helper pushes to the URL it was given, which Git rewrites once.
    assert_eq!(
        push_urls(&repo, &[], "fork"),
        ["git@forge.test:someone/app.git"]
    );
}

#[tokio::test]
async fn equally_long_push_rewrites_still_go_to_the_base_git_meets_first() {
    let root = tempfile::tempdir().unwrap();
    let user = [
        ("git@forge.test:", "https://forge.test/unused/"),
        ("ssh://git@forge.test/", "https://forge.test/"),
        ("git@forge.test:", "https://forge.test/"),
    ];
    let (repo, rewrites) = gated(root.path(), &user).await;
    let git = |args: &[&str]| crate::test_support::git(&repo, args);
    git(&[
        "remote",
        "add",
        "fork",
        "https://forge.test/someone/app.git",
    ]);

    assert_eq!(
        push_urls(&repo, &rewrites, "fork"),
        ["shoal::https://forge.test/someone/app.git"]
    );
    assert_eq!(
        push_urls(&repo, &[], "fork"),
        ["git@forge.test:someone/app.git"]
    );
}

#[test]
fn a_push_lists_the_refs_where_the_users_push_rewrite_sends_it() {
    let rewrites = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        (pairs.iter())
            .map(|(base, prefix)| ((*base).to_owned(), (*prefix).to_owned()))
            .collect()
    };
    let url = "https://forge/team/app.git";
    assert_eq!(push_destination(&[], url), None);
    let longest = rewrites(&[
        ("git@forge:", "https://forge/"),
        ("git@writer:", "https://forge/team/"),
    ]);
    assert_eq!(
        push_destination(&longest, url).as_deref(),
        Some("git@writer:app.git")
    );
    // Of equally long prefixes, the base Git meets first wins, wherever its
    // prefix appears.
    let tied = rewrites(&[
        ("git@first:", "https://forge/unused/"),
        ("git@second:", "https://forge/"),
        ("git@first:", "https://forge/"),
    ]);
    assert_eq!(
        push_destination(&tied, url).as_deref(),
        Some("git@first:team/app.git")
    );
}

#[tokio::test]
async fn a_push_rewrites_destination_is_listed_past_the_fetch_rewrites() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    std::fs::create_dir(root.join("mirror")).unwrap();
    crate::test_support::repository(&root.join("mirror"), "app.git");
    crate::test_support::git(&root, &["init", "--quiet", "--bare", "writer/app.git"]);
    let writer = root.join("writer/app.git").display().to_string();
    let repo = crate::test_support::repository(&root, "repo");
    let fetch_rewrite = format!("url.{}/mirror/.insteadOf", root.display());
    let writer_prefix = format!("{}/writer/", root.display());
    crate::test_support::git(&repo, &["config", &fetch_rewrite, &writer_prefix]);
    let plain = crate::test_support::git(&repo, &["ls-remote", "--", &writer]);
    assert!(!plain.is_empty(), "ls-remote reads the mirror: {plain}");
    let mut listing = listing_unrewritten(&writer);
    let output = listing.current_dir(&repo).output().await.unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
}
