use super::*;
use crate::test_support::{commit, git, git_with_identity};

#[tokio::test]
async fn outputs_holding_a_tracked_file_are_left_out() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-b", "main"]);
    for file in ["vendor/lib.rs", "target/built", "vend/x"] {
        std::fs::create_dir_all(repo.join(file).parent().unwrap()).unwrap();
        std::fs::write(repo.join(file), "x").unwrap();
    }
    git(repo, &["add", "vendor/lib.rs"]);
    let outputs = ["target", "vendor", "vend", "missing", "vendor/", "./vendor"];
    let outputs = outputs.map(String::from);

    let untracked = untracked_outputs(repo, &outputs).await.unwrap();

    assert_eq!(untracked, ["target", "vend", "missing"]);
}

#[test]
fn an_output_holds_files_below_it_however_it_is_spelled() {
    for output in [
        "web/node_modules",
        "web/node_modules/",
        "web//node_modules",
        "./web/node_modules",
    ] {
        assert!(holds(output, "web/node_modules/lib.js"), "{output}");
        assert!(holds(output, "web/node_modules"), "{output}");
        assert!(!holds(output, "web/node_modules_old/lib.js"), "{output}");
        assert!(!holds(output, "web"), "{output}");
    }
    assert!(!holds(".", "anything"));
}

#[tokio::test]
async fn an_output_holding_a_submodule_file_is_left_out() {
    let temp = tempfile::tempdir().unwrap();
    let (sub, repo) = (temp.path().join("sub"), temp.path().join("repo"));
    for dir in [&sub, &repo] {
        std::fs::create_dir_all(dir).unwrap();
        git(dir, &["init", "-b", "main"]);
    }
    std::fs::create_dir_all(sub.join("out")).unwrap();
    std::fs::write(sub.join("out/file"), "x").unwrap();
    commit(&sub, "out/file");
    let url = sub.to_str().unwrap();
    git(
        &repo,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            url,
            "lib",
        ],
    );
    let outputs = ["lib/out", "lib/target"].map(String::from);

    let untracked = untracked_outputs(&repo, &outputs).await.unwrap();

    assert_eq!(untracked, ["lib/target"]);
    git_with_identity(&repo, &["commit", "-m", "add submodule"]);
    git(&repo, &["config", "submodule.lib.ignore", "all"]);
    std::fs::write(repo.join("lib/out/file"), "changed").unwrap();
    let changed = changed_since(&repo, "HEAD").await.unwrap();
    assert!(
        matches!(&changed, Changes::Indirect(path) if path == "lib"),
        "{changed:?}"
    );
}

#[tokio::test]
async fn a_worktree_holds_untracked_files_whether_or_not_git_ignores_them() -> Result<()> {
    let root = tempfile::tempdir()?;
    let repo = crate::test_support::repository(root.path(), "repo");
    std::fs::write(repo.join(".gitignore"), "target/\n")?;
    crate::test_support::commit(&repo, ".gitignore");
    std::fs::create_dir_all(repo.join("target/debug"))?;
    assert!(!holds_untracked(&repo).await?);
    std::fs::write(repo.join("target/debug/app"), "built")?;
    assert!(holds_untracked(&repo).await?);
    std::fs::remove_dir_all(repo.join("target"))?;
    std::fs::write(repo.join("notes"), "mine")?;
    assert!(holds_untracked(&repo).await?);
    Ok(())
}

#[tokio::test]
async fn changes_since_seed_include_commits_edits_and_unignored_files() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let repo = temp.path();
    git(repo, &["init", "-b", "main"]);
    std::fs::write(repo.join(".gitignore"), "target/\n")?;
    commit(repo, ".gitignore");
    let seed = head(repo).await?;
    std::fs::write(repo.join("added"), "new")?;
    commit(repo, "added");
    std::fs::write(repo.join(".gitignore"), "target/\nother\n")?;
    std::fs::write(repo.join("extra"), "extra")?;
    std::fs::create_dir(repo.join("target"))?;
    std::fs::write(repo.join("target/app"), "ignored")?;
    let changed = changed_since(repo, seed.as_str()).await?;
    let Changes::Paths(paths) = changed else {
        panic!("{changed:?}")
    };
    assert_eq!(
        paths,
        HashSet::from(["added", ".gitignore", "extra"].map(String::from))
    );
    Ok(())
}

#[tokio::test]
async fn retargeted_symlink_is_an_indirect_seed_input() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let repo = temp.path();
    git(repo, &["init", "-b", "main"]);
    std::os::unix::fs::symlink("a.h", repo.join("input.h"))?;
    git(repo, &["add", "input.h"]);
    git_with_identity(repo, &["commit", "-m", "add header link"]);
    std::os::unix::fs::symlink("b.h", repo.join("new"))?;
    std::fs::rename(repo.join("new"), repo.join("input.h"))?;
    let changed = changed_since(repo, "HEAD").await?;
    assert!(
        matches!(&changed, Changes::Indirect(path) if path == "input.h"),
        "{changed:?}"
    );
    Ok(())
}

#[tokio::test]
async fn an_untracked_nested_repository_is_an_indirect_seed_input() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let repo = temp.path();
    git(repo, &["init", "-b", "main"]);
    std::fs::write(repo.join("source"), "source")?;
    commit(repo, "source");
    let vendor = repo.join("vendor");
    std::fs::create_dir(&vendor)?;
    git(&vendor, &["init", "-b", "main"]);
    std::fs::write(vendor.join("header.h"), "changed")?;
    commit(&vendor, "header.h");
    let changed = changed_since(repo, "HEAD").await?;
    assert!(
        matches!(&changed, Changes::Indirect(path) if Path::new(path) == Path::new("vendor")),
        "{changed:?}"
    );
    Ok(())
}
