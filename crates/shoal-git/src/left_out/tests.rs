use std::fs;

use super::*;
use crate::test_support::git;

fn write(root: &Path, path: &str, contents: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn paths(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|path| (*path).to_owned()).collect()
}

#[tokio::test]
async fn split_leaves_out_tagged_directories_and_large_files() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    tag_as_cache(&root.join("target-opt1"));
    write(root, "target-opt1/debug/app", "binary");
    tag_as_cache(&root.join("target-opt1/nested"));
    write(
        root,
        "lookalike/CACHEDIR.TAG",
        "Not a signature, just a file\n",
    );
    write(root, "lookalike/notes", "notes");
    tag_as_cache(root);
    write(root, "src/new.rs", "small");
    write(root, "data/dump", &"x".repeat(100));
    let listed = paths(&[
        "CACHEDIR.TAG",
        "data/dump",
        "lookalike/CACHEDIR.TAG",
        "lookalike/notes",
        "src/new.rs",
        "target-opt1/CACHEDIR.TAG",
        "target-opt1/debug/app",
        "target-opt1/nested/CACHEDIR.TAG",
    ]);

    let untracked = split(root, listed, 64).await.unwrap();

    assert_eq!(
        untracked,
        Untracked {
            kept: paths(&[
                "CACHEDIR.TAG",
                "lookalike/CACHEDIR.TAG",
                "lookalike/notes",
                "src/new.rs",
            ]),
            left_out: LeftOut {
                cache_dirs: paths(&["target-opt1"]),
                large_files: paths(&["data/dump"]),
            },
        }
    );
}

#[test]
fn ignore_patterns_match_only_the_paths_left_out() {
    let left_out = LeftOut {
        cache_dirs: paths(&["build"]),
        large_files: paths(&["out/*we[i]rd ", "!note", "back\\slash?"]),
    };

    assert_eq!(
        ignore_patterns(&left_out),
        paths(&[
            "/build/",
            "/out/\\*we\\[i]rd\\ ",
            "/!note",
            "/back\\\\slash\\?"
        ])
    );
}

#[tokio::test]
async fn stage_takes_untracked_files_into_an_index_that_tracks_nothing() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path();
    git(repo, &["init", "--quiet"]);
    write(repo, "notes", "notes");
    let command = |args: &[&str]| {
        let mut command = crate::command(repo);
        command.args(args);
        command
    };

    let left_out = stage(repo, command).await.unwrap();

    assert!(left_out.is_empty(), "{left_out:?}");
    assert_eq!(git(repo, &["ls-files"]), "notes\n");
}
