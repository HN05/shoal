use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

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
    let pushes = |url: &str| Rewrite {
        url: url.to_owned(),
        uses: Uses::Pushes,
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
            Rewrite {
                url: "ssh://forge/o/r".to_owned(),
                uses: Uses::All,
            },
        ]
    );
}

#[test]
fn a_push_rewrite_on_a_gated_host_is_restated() {
    let urls = crate::git::RemoteUrls {
        fetch: vec!["https://forge/o/r".into()],
        push: Vec::new(),
        push_rewrites: vec![
            ("git@forge:".into(), "https://forge/team/".into()),
            ("git@other:".into(), "https://other/".into()),
            ("shoal::https://forge/o/".into(), "https://forge/o/".into()),
        ],
    };
    let gated: Vec<String> = (rewrites_of(&urls).unwrap().into_iter())
        .map(|rewrite| rewrite.url)
        .collect();
    assert!(
        gated.contains(&"https://forge/team/".to_owned()),
        "{gated:?}"
    );
    assert!(!gated.contains(&"https://other/".to_owned()), "{gated:?}");
    assert!(!gated.contains(&"https://forge/o/".to_owned()), "{gated:?}");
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
fn strip_drops_the_gate_and_renumbers_the_other_settings() {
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
    command
        .env("GIT_CONFIG_COUNT", "3")
        .env("GIT_CONFIG_SYSTEM", "/gate/gitconfig")
        .env(UNGATED_GIT_CONFIG_SYSTEM, "=/etc/gitconfig")
        .env(UNGATED_GIT_CONFIG_NOSYSTEM, "-");

    strip(&mut command, &Default::default());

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
    assert_eq!(get("GIT_CONFIG_SYSTEM").as_deref(), Some("/etc/gitconfig"));
    assert_eq!(get(UNGATED_GIT_CONFIG_SYSTEM), None);
}

/// Variables as lists of `(name, value)` give them.
fn lookup<'a>(variables: &'a [(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
    |name| {
        (variables.iter())
            .find(|(variable, _)| *variable == name)
            .map(|(_, value)| OsString::from(value))
    }
}

/// What a command does with variables, as a list of `(name, value)`
/// gives it, `None` for a removal.
fn sets<'a>(
    variables: &'a [(&str, Option<&str>)],
) -> impl Fn(&str) -> Option<Option<OsString>> + 'a {
    |name| {
        (variables.iter())
            .find(|(variable, _)| *variable == name)
            .map(|(_, value)| value.map(OsString::from))
    }
}

/// The variables of a gate that recorded `system` and `no_system`.
fn gate(system: &'static str, no_system: &'static str) -> [(&'static str, &'static str); 3] {
    [
        ("GIT_CONFIG_SYSTEM", "/gate/gitconfig"),
        (UNGATED_GIT_CONFIG_SYSTEM, system),
        (UNGATED_GIT_CONFIG_NOSYSTEM, no_system),
    ]
}

#[test]
fn strip_restores_what_the_gate_recorded_under_the_commands_own_settings() {
    let changes = |set: &[(&str, Option<&str>)], inherited: &[(&str, &str)]| {
        let mut changes = ungating(sets(set), lookup(inherited));
        changes.sort();
        changes
    };
    let restored = |system: Option<&str>, no_system: Option<&str>| {
        let mut changes = vec![
            (UNGATED_GIT_CONFIG_SYSTEM, None),
            (UNGATED_GIT_CONFIG_NOSYSTEM, None),
            ("GIT_CONFIG_SYSTEM", system.map(OsString::from)),
            ("GIT_CONFIG_NOSYSTEM", no_system.map(OsString::from)),
        ];
        changes.sort();
        changes
    };
    assert_eq!(changes(&[], &[]), []);
    assert_eq!(changes(&[], &gate("-", "=1")), restored(None, Some("1")));
    // An inherited gate leaves what a publish's own environment sets.
    let space = [("GIT_CONFIG_SYSTEM", Some("/space/gitconfig"))];
    let mut kept = restored(None, Some("1"));
    kept.retain(|(name, _)| *name != "GIT_CONFIG_SYSTEM");
    assert_eq!(changes(&space, &gate("-", "=1")), kept);
    // The command's own gate gives way entirely.
    let own = [
        ("GIT_CONFIG_SYSTEM", Some("/gate/gitconfig")),
        (UNGATED_GIT_CONFIG_SYSTEM, Some("=/opt/gitconfig")),
        (UNGATED_GIT_CONFIG_NOSYSTEM, Some("-")),
    ];
    assert_eq!(changes(&own, &[]), restored(Some("/opt/gitconfig"), None));
}

/// The system config file [`Selectors`] pick in `/work` for a command that
/// sets `set` over the `inherited` variables, where Git's own is
/// `/etc/gitconfig`.
fn ungated(set: &[(&str, Option<&str>)], inherited: &[(&str, &str)]) -> Option<PathBuf> {
    let own = || Some(PathBuf::from("/etc/gitconfig"));
    let selectors = Selectors::of(sets(set), lookup(inherited));
    selectors.file(Path::new("/work"), own).unwrap()
}

#[test]
fn the_gate_includes_the_system_config_git_reads_without_it() {
    let etc = Some(PathBuf::from("/etc/gitconfig"));
    assert_eq!(ungated(&[], &[]), etc);
    assert_eq!(ungated(&[], &[("GIT_CONFIG_NOSYSTEM", "false")]), etc);
    assert_eq!(ungated(&[], &[("GIT_CONFIG_NOSYSTEM", "1")]), None);
    assert_eq!(
        ungated(&[], &[("GIT_CONFIG_SYSTEM", "/opt/gitconfig")]),
        Some(PathBuf::from("/opt/gitconfig"))
    );
    assert_eq!(
        ungated(&[("GIT_CONFIG_SYSTEM", Some("conf/gitconfig"))], &[]),
        Some(PathBuf::from("/work/conf/gitconfig"))
    );
    assert_eq!(ungated(&[("GIT_CONFIG_SYSTEM", Some(""))], &[]), None);
    // What the command sets wins over what it inherits.
    let inherited = [("GIT_CONFIG_SYSTEM", "/opt/gitconfig")];
    assert_eq!(ungated(&[("GIT_CONFIG_SYSTEM", None)], &inherited), etc);
    assert_eq!(
        ungated(&[("GIT_CONFIG_NOSYSTEM", Some("1"))], &inherited),
        None
    );
}

#[test]
fn an_inherited_gate_gives_way_to_what_it_recorded() {
    let opt = Some(PathBuf::from("/opt/gitconfig"));
    assert_eq!(ungated(&[], &gate("=/opt/gitconfig", "-")), opt);
    assert_eq!(ungated(&[], &gate("-", "=1")), None);
    assert_eq!(ungated(&[], &gate("=", "-")), None);
    // A nested launch's own variables replace what the gate recorded.
    let space = Some(PathBuf::from("/space/gitconfig"));
    let named = [("GIT_CONFIG_SYSTEM", Some("/space/gitconfig"))];
    assert_eq!(ungated(&named, &gate("=/opt/gitconfig", "-")), space);
    assert_eq!(ungated(&named, &gate("=", "-")), space);
    // Git reads no system file under `GIT_CONFIG_NOSYSTEM`, whatever
    // `GIT_CONFIG_SYSTEM` names.
    assert_eq!(ungated(&named, &gate("-", "=1")), None);
    let removed = [("GIT_CONFIG_SYSTEM", None)];
    let etc = Some(PathBuf::from("/etc/gitconfig"));
    assert_eq!(ungated(&removed, &gate("=/opt/gitconfig", "-")), etc);
}

#[test]
fn relative_search_path_entries_start_from_the_commands_directory() {
    let search_path = std::env::join_paths(["tools", "/usr/bin"]).unwrap();
    assert_eq!(
        search_path_in(Path::new("/work"), &search_path),
        std::env::join_paths(["/work/tools", "/usr/bin"]).unwrap()
    );
}

#[test]
fn the_gate_includes_the_system_config_the_commands_environment_names() {
    let root = tempfile::tempdir().unwrap();
    let config = SystemConfig {
        rewrites: vec![Rewrite {
            url: "https://forge/".to_owned(),
            uses: Uses::Pushes,
        }],
    };
    let file = root.path().join("gitconfig");
    let mut command = Command::new("git");
    command
        .current_dir(root.path())
        .env("GIT_CONFIG_SYSTEM", "space/gitconfig")
        .env_remove("GIT_CONFIG_NOSYSTEM");

    config
        .apply(&mut command, &file, &Default::default())
        .unwrap();

    let space = root.path().join("space/gitconfig");
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(
        written.contains(&format!("path = \"{}\"", space.display())),
        "{written}"
    );
    let get = |name: &str| super::super::config_env::variable(&command, name, &Default::default());
    assert_eq!(get("GIT_CONFIG_SYSTEM"), Some(file.into_os_string()));
    assert_eq!(
        get(UNGATED_GIT_CONFIG_SYSTEM),
        Some("=space/gitconfig".into())
    );
    assert_eq!(get(UNGATED_GIT_CONFIG_NOSYSTEM), Some("-".into()));
}

#[test]
fn the_rendered_file_reads_back_as_the_rewrites_and_includes_the_ungated_file() {
    let root = tempfile::tempdir().unwrap();
    let ungated = root.path().join("odd \"system\" config");
    std::fs::write(&ungated, "[user]\n\tname = Included\n").unwrap();
    let rewrites = [
        Rewrite {
            url: r#"https://forge/"quoted"\path/"#.to_owned(),
            uses: Uses::Pushes,
        },
        Rewrite {
            url: "ssh://forge/o/r".to_owned(),
            uses: Uses::All,
        },
    ];
    let file = root.path().join("gitconfig");
    std::fs::write(&file, render(&rewrites, Some(&ungated)).unwrap()).unwrap();

    let listed = crate::test_support::git(
        root.path(),
        &[
            "config",
            "--file",
            file.to_str().unwrap(),
            "--includes",
            "--list",
        ],
    );
    assert_eq!(
        listed.lines().collect::<Vec<_>>(),
        [
            r#"url.shoal::https://forge/"quoted"\path/.pushinsteadof=https://forge/"quoted"\path/"#,
            "url.shoal::ssh://forge/o/r.insteadof=ssh://forge/o/r",
            &format!("include.path={}", ungated.display()),
            "user.name=Included",
        ],
        "{listed}"
    );
}

/// Where a push to `remote` of `repo` goes: with the gate `config` as the
/// agent pushes, or without, as the helper pushes.
async fn push_urls(repo: &Path, config: Option<&SystemConfig>, remote: &str) -> Vec<String> {
    let mut command = Command::new(crate::git::PROGRAM);
    command
        .current_dir(repo)
        .args(["remote", "get-url", "--push", "--all", remote]);
    let directory = tempfile::tempdir().unwrap();
    if let Some(config) = config {
        let file = directory.path().join("gitconfig");
        // The command inherits this test process's environment, whose
        // `PATH` finds the Git it runs.
        let inherited = crate::env::Environment::inherited();
        config.apply(&mut command, &file, &inherited).unwrap();
    }
    let output = command.output().await.unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A repository with `origin` at `https://forge.test/team/app.git` and the
/// push rewrites `user` configures, and the agent's gate for it.
async fn gated(root: &Path, user: &[(&str, &str)]) -> (PathBuf, SystemConfig) {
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
    let config = SystemConfig::of(&repo).await.unwrap().unwrap();
    (repo, config)
}

#[tokio::test]
async fn a_remote_added_after_the_rewrites_pushes_through_the_helper() {
    let root = tempfile::tempdir().unwrap();
    let (repo, config) = gated(root.path(), &[]).await;
    let git = |args: &[&str]| crate::test_support::git(&repo, args);
    git(&["remote", "add", "fork", "git@forge.test:someone/app.git"]);
    git(&[
        "remote",
        "add",
        "elsewhere",
        "https://other.test/team/app.git",
    ]);

    assert_eq!(
        push_urls(&repo, Some(&config), "fork").await,
        ["shoal::git@forge.test:someone/app.git"]
    );
    assert_eq!(
        push_urls(&repo, Some(&config), "elsewhere").await,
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
    let (repo, config) = gated(root.path(), &user).await;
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
            push_urls(&repo, Some(&config), remote).await,
            [format!("shoal::{original}")]
        );
    }
    // The helper pushes to the URL it was given, which Git rewrites once.
    assert_eq!(
        push_urls(&repo, None, "fork").await,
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
    let (repo, config) = gated(root.path(), &user).await;
    let git = |args: &[&str]| crate::test_support::git(&repo, args);
    git(&[
        "remote",
        "add",
        "fork",
        "https://forge.test/someone/app.git",
    ]);

    assert_eq!(
        push_urls(&repo, Some(&config), "fork").await,
        ["shoal::https://forge.test/someone/app.git"]
    );
    assert_eq!(
        push_urls(&repo, None, "fork").await,
        ["git@forge.test:someone/app.git"]
    );
}

#[tokio::test]
async fn a_url_that_equals_a_users_push_rewrite_prefix_pushes_through_the_helper() {
    let root = tempfile::tempdir().unwrap();
    let mirror = "https://forge.test/team/mirror.git";
    let user = [("git@forge.test:team/app.git", mirror)];
    let (repo, config) = gated(root.path(), &user).await;
    crate::test_support::git(&repo, &["remote", "add", "mirror", mirror]);

    assert_eq!(
        push_urls(&repo, Some(&config), "mirror").await,
        [format!("shoal::{mirror}")]
    );
    assert_eq!(
        push_urls(&repo, None, "mirror").await,
        ["git@forge.test:team/app.git"]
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
    let mut listing = listing_unrewritten(&writer, &Default::default());
    let output = listing.current_dir(&repo).output().await.unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
}

#[tokio::test]
async fn a_push_source_names_the_branch_head_has_checked_out() {
    let root = tempfile::tempdir().unwrap();
    let repo = crate::test_support::repository(root.path(), "repo");
    crate::test_support::git(&repo, &["switch", "-q", "-c", "topic"]);
    // Git runs the helper in the repository; nextest gives the test a
    // process of its own.
    std::env::set_current_dir(&repo).unwrap();
    let branch = |name: &str| Some(shoal_refs::BranchName::from(name));
    assert_eq!(
        source_branch("HEAD", &Default::default()).await,
        branch("topic")
    );
    assert_eq!(
        source_branch("refs/heads/other", &Default::default()).await,
        branch("other")
    );
    assert_eq!(
        source_branch(&"a".repeat(40), &Default::default()).await,
        None
    );
    crate::test_support::git(&repo, &["switch", "-q", "--detach"]);
    assert_eq!(source_branch("HEAD", &Default::default()).await, None);
}
