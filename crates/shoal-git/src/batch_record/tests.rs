use super::*;
use crate::test_support::{git, repository};

#[tokio::test]
async fn a_record_reads_back_and_is_the_same_commit_in_every_clone() {
    let root = tempfile::tempdir().unwrap();
    let (one, two) = (repository(root.path(), "one"), root.path().join("two"));
    git(
        root.path(),
        &["clone", "--quiet", one.to_str().unwrap(), "two"],
    );
    let tip = CommitId::from(git(&one, &["rev-parse", "HEAD"]).trim());
    let message = "Merge queue batch\n\npr 1\n";

    let written = write(&one, &tip, message).await.unwrap();

    assert_eq!(write(&two, &tip, message).await.unwrap(), written);
    let read = read(&one, &written).await.unwrap();
    assert_eq!(
        read,
        Record {
            tip,
            message: message.to_owned()
        }
    );
    let files = git(&one, &["ls-tree", "-r", "--name-only", written.as_str()]);
    assert_eq!(files, "");
}

#[tokio::test]
async fn a_commit_of_several_parents_is_no_record() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let tree = git(&repo, &["rev-parse", "HEAD^{tree}"]);
    let identity = [
        "-c",
        "user.name=a",
        "-c",
        "user.email=a@b",
        "commit-tree",
        tree.trim(),
    ];
    let root = git(&repo, &[&identity[..], &["-m", "root"]].concat());
    let parents = ["-p", head.trim(), "-p", root.trim(), "-m", "merge"];
    let merge = git(&repo, &[&identity[..], &parents[..]].concat());

    let error = read(&repo, &CommitId::from(merge.trim()))
        .await
        .unwrap_err();

    assert!(
        format!("{error:#}").contains("several parents"),
        "{error:#}"
    );
}
