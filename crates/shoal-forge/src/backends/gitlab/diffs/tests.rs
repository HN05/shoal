use serde_json::json;

use super::*;

/// What a merge request's diffs list for an edit, an added, an empty, a
/// deleted, a renamed and edited file, a mode change, and files whose names
/// Git quotes.
fn listed() -> Vec<Value> {
    let file =
        |old: &str, new: &str, modes: (&str, &str), flags: (bool, bool, bool), diff: &str| {
            let (added, deleted, renamed) = flags;
            json!({
                "old_path": old, "new_path": new, "a_mode": modes.0, "b_mode": modes.1,
                "new_file": added, "deleted_file": deleted, "renamed_file": renamed, "diff": diff,
            })
        };
    let kept = ("100644", "100644");
    let edited = (false, false, false);
    vec![
        file(
            "edited.txt",
            "edited.txt",
            kept,
            edited,
            "@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n",
        ),
        file(
            "added.txt",
            "added.txt",
            ("0", "100644"),
            (true, false, false),
            "@@ -0,0 +1 @@\n+new\n",
        ),
        file(
            "empty.txt",
            "empty.txt",
            ("0", "100644"),
            (true, false, false),
            "",
        ),
        file(
            "gone.txt",
            "gone.txt",
            ("100644", "0"),
            (false, true, false),
            "@@ -1 +0,0 @@\n-gone\n",
        ),
        file(
            "old.txt",
            "new.txt",
            kept,
            (false, false, true),
            "@@ -1,2 +1,2 @@\n a\n-b\n+B",
        ),
        file("run.sh", "run.sh", ("100644", "100755"), edited, ""),
        file(
            "tab\tand \"quote\".txt",
            "tab\tand \"quote\".txt",
            kept,
            edited,
            "@@ -1 +1 @@\n-x\n+y\n",
        ),
        file(
            "back\\slash.txt",
            "new\nline ø.txt",
            kept,
            (false, false, true),
            "",
        ),
    ]
}

/// The files of the merge request's base.
const BASE: &[(&str, &str)] = &[
    ("edited.txt", "one\ntwo\nthree\n"),
    ("gone.txt", "gone\n"),
    ("old.txt", "a\nb\n"),
    ("run.sh", "echo hi\n"),
    ("tab\tand \"quote\".txt", "x\n"),
    ("back\\slash.txt", "same\n"),
];

#[test]
fn a_rebuilt_diff_applies_to_the_merge_request_s_base() -> Result<()> {
    let diff = rebuilt(&listed())?;
    let base = tempfile::tempdir()?;
    for (path, text) in BASE {
        std::fs::write(base.path().join(path), text)?;
    }
    let checked = git_apply_check(base.path(), &diff)?;
    let errors = String::from_utf8_lossy(&checked.stderr);
    assert!(checked.status.success(), "{errors}\n{diff}");
    Ok(())
}

#[test]
fn a_rebuilt_diff_names_what_happened_to_each_file() -> Result<()> {
    let diff = rebuilt(&listed())?;
    for header in [
        "diff --git a/added.txt b/added.txt\nnew file mode 100644\n--- /dev/null\n+++ b/added.txt\n",
        "diff --git a/empty.txt b/empty.txt\nnew file mode 100644\ndiff --git",
        "deleted file mode 100644\n--- a/gone.txt\n+++ /dev/null\n",
        "rename from old.txt\nrename to new.txt\n--- a/old.txt\n+++ b/new.txt\n",
        "+B\ndiff --git a/run.sh b/run.sh\nold mode 100644\nnew mode 100755\n",
        "diff --git \"a/tab\\tand \\\"quote\\\".txt\" \"b/tab\\tand \\\"quote\\\".txt\"\n\
         --- \"a/tab\\tand \\\"quote\\\".txt\"\n",
        "rename from \"back\\\\slash.txt\"\nrename to \"new\\nline \\303\\270.txt\"\n",
    ] {
        assert!(diff.contains(header), "{header:?} in:\n{diff}");
    }
    Ok(())
}

/// A file GitLab says it left out, or an edited file without hunks, would
/// drop from the diff unnoticed.
#[test]
fn a_file_whose_hunks_gitlab_left_out_refuses_the_rebuild() {
    let without_hunks = |field: Option<&str>| {
        let mut files = listed();
        files[0]["diff"] = "".into();
        if let Some(field) = field {
            files[0][field] = true.into();
        }
        rebuilt(&files)
    };
    for field in [Some("too_large"), Some("collapsed"), None] {
        let refused = without_hunks(field).unwrap_err().to_string();
        assert!(refused.contains("edited.txt"), "{field:?}: {refused}");
    }
}

/// What `git apply --check` says of `diff` in `directory`, run apart from
/// any repository, config or Git variable of the test's own.
fn git_apply_check(directory: &std::path::Path, diff: &str) -> Result<std::process::Output> {
    let patch = tempfile::NamedTempFile::new()?.into_temp_path();
    std::fs::write(&patch, diff)?;
    let mut git = std::process::Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            git.env_remove(name);
        }
    }
    let parent = directory.parent().context("the directory has a parent")?;
    git.args(["apply", "--check"])
        .arg(&patch)
        .current_dir(directory)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CEILING_DIRECTORIES", parent);
    Ok(git.output()?)
}
