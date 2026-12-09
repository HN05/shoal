use super::switch_selectors;
use crate::{git::PROGRAM, test_support::isolate};
use shoal_refs::check_branch_name;

#[test]
fn a_bare_name_completes_only_where_one_remote_alone_has_it() {
    let refs = [
        "refs/heads/main",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/main",
        "refs/remotes/origin/shared",
        "refs/remotes/upstream/shared",
        "refs/remotes/origin/solo",
    ]
    .map(String::from);
    assert_eq!(
        switch_selectors(&refs),
        [
            "main",
            "origin/main",
            "origin/shared",
            "upstream/shared",
            "origin/solo",
            "solo",
        ]
    );
}

#[test]
fn branch_names_are_those_git_accepts() {
    let outside = tempfile::tempdir().unwrap();
    let names = [
        "fix",
        "a/b",
        "@",
        "a/@",
        "@/a",
        "refs/heads/x",
        "x.lock.y",
        "ü",
        "a@b",
        "a{b",
        "HEAD/x",
        "foo/HEAD",
        "a-",
        "a@",
        "@a",
        "@{-1}",
        "-x",
        "-",
        "",
        "a.lock",
        "a/.b",
        ".a",
        "a..b",
        "...",
        "a/./b",
        "a/",
        "/a",
        "a//b",
        "a.",
        "a@{b",
        "a b",
        "a~b",
        "a^b",
        "a:b",
        "a?b",
        "a*b",
        "a[b",
        "a\\b",
        "a\tb",
        "a\x7fb",
        "x\n",
        "a/b.lock/c",
        "a.lock/b",
        ".lock",
        "x/.lock",
        "a.lock.",
    ];
    for name in names {
        let output = isolate(&mut std::process::Command::new(PROGRAM), outside.path())
            .args(["check-ref-format", "--branch", name])
            .output()
            .unwrap();
        assert_eq!(
            check_branch_name(name).is_ok(),
            output.status.success(),
            "{name:?}"
        );
    }
}

#[test]
fn a_new_branch_may_take_the_name_head() {
    check_branch_name("HEAD").unwrap();
}

#[tokio::test]
async fn a_rename_moves_a_short_push_refspec_to_the_new_name() -> anyhow::Result<()> {
    use crate::test_support::{git, repository};
    let root = tempfile::tempdir()?;
    let repo = repository(root.path(), "repo");
    git(&repo, &["branch", "topic"]);
    git(
        &repo,
        &["config", "remote.origin.push", "topic:review-topic"],
    );
    super::rename(&repo, &"topic".into(), &"fix".into()).await?;
    let target = crate::git::push_target(&repo, &"fix".into()).await?;
    assert_eq!(target.branch.as_str(), "review-topic");
    let refspecs = git(&repo, &["config", "--get-all", "remote.origin.push"]);
    assert_eq!(refspecs.trim(), "refs/heads/fix:refs/heads/review-topic");
    Ok(())
}

#[tokio::test]
async fn a_rename_leaves_an_included_push_refspec_alone() -> anyhow::Result<()> {
    use crate::test_support::{git, repository};
    let root = tempfile::tempdir()?;
    let repo = repository(root.path(), "repo");
    git(&repo, &["branch", "topic"]);
    let included = root.path().join("included.cfg");
    std::fs::write(
        &included,
        "[remote \"origin\"]\n\tpush = topic:review-topic\n",
    )?;
    git(
        &repo,
        &["config", "include.path", &included.to_string_lossy()],
    );
    super::rename(&repo, &"topic".into(), &"fix".into()).await?;
    // A retry settles the same way.
    crate::git::settle_push_refspecs(&repo, &"fix".into(), &"topic".into()).await?;
    let text = std::fs::read_to_string(&included)?;
    assert!(text.contains("push = topic:review-topic"), "{text}");
    Ok(())
}

#[tokio::test]
async fn a_rename_keeps_a_source_only_push_refspec_pushing_where_it_did() -> anyhow::Result<()> {
    use crate::test_support::{git, repository};
    let root = tempfile::tempdir()?;
    let repo = repository(root.path(), "repo");
    git(&repo, &["branch", "topic"]);
    git(&repo, &["config", "remote.origin.push", "topic"]);
    super::rename(&repo, &"topic".into(), &"fix".into()).await?;
    let refspecs = git(&repo, &["config", "--get-all", "remote.origin.push"]);
    assert_eq!(refspecs.trim(), "refs/heads/fix:refs/heads/topic");
    Ok(())
}
