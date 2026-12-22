use std::fs;

use tempfile::TempDir;

use super::*;

fn generated() -> Generated {
    let mut generated = Generated::default();
    generated.insert("api/openrpc.json", "{}\n".into());
    generated.insert("bindings/python/threads.py", "def post(): ...\n".into());
    generated.own("bindings");
    generated
}

fn tree(files: &[(&str, &str)]) -> TempDir {
    let root = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let path = root.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    root
}

#[test]
fn current_files_differ_in_nothing() {
    let root = tree(&[
        ("api/openrpc.json", "{}\n"),
        ("bindings/python/threads.py", "def post(): ...\n"),
        ("api/notes.md", "outside the generated directories\n"),
    ]);

    let differences = compare(root.path(), &generated()).unwrap();

    assert_eq!(differences, []);
}

#[test]
fn compare_names_stale_missing_and_unexpected_files() {
    let root = tree(&[
        ("api/openrpc.json", "{\"old\": true}\n"),
        ("bindings/lua/threads.lua", "return {}\n"),
    ]);

    let differences = compare(root.path(), &generated()).unwrap();

    assert_eq!(
        differences,
        [
            Difference::Stale {
                path: "api/openrpc.json".into(),
                committed: "{\"old\": true}\n".into(),
            },
            Difference::Missing {
                path: "bindings/python/threads.py".into()
            },
            Difference::Unexpected {
                path: "bindings/lua/threads.lua".into()
            },
        ]
    );
}

#[test]
fn applying_the_differences_leaves_none() {
    let root = tree(&[
        ("api/openrpc.json", "{\"old\": true}\n"),
        ("bindings/lua/threads.lua", "return {}\n"),
    ]);
    let generated = generated();
    let differences = compare(root.path(), &generated).unwrap();

    apply(root.path(), &generated, &differences).unwrap();

    assert_eq!(compare(root.path(), &generated).unwrap(), []);
    assert!(!root.path().join("bindings/lua/threads.lua").exists());
}

#[test]
fn the_report_shows_each_stale_files_diff_and_the_regeneration_command() {
    let generated = generated();
    let differences = [Difference::Stale {
        path: "api/openrpc.json".into(),
        committed: "{\"old\": true}\n".into(),
    }];

    let report = report(&generated, &differences);

    let expected = "--- a/api/openrpc.json\n+++ b/api/openrpc.json\n@@ -1,1 +1,1 @@\n\
        -{\"old\": true}\n+{}\n";
    assert!(report.contains(expected), "{report}");
    let regenerate = format!("Run `{REGENERATE}` and commit the files it writes.\n");
    assert!(report.ends_with(&regenerate), "{report}");
}

#[test]
fn a_second_generation_with_other_bytes_names_the_file() {
    let mut second = generated();
    second.insert("api/openrpc.json", "{ }\n".into());

    let paths = generated().nondeterministic(&second);

    assert_eq!(paths, [PathBuf::from("api/openrpc.json")]);
}
