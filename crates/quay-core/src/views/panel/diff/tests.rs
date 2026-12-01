use super::{LineKind, parse};

const DIFF: &str = "\
diff --git a/src/lib.rs b/src/lib.rs
index 1111111..2222222 100644
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -3,3 +3,4 @@ fn main() {
 keep
-old
+new
+added
\\ No newline at end of file
diff --git a/old.rs b/new.rs
similarity index 90%
rename from old.rs
rename to new.rs
diff --git a/logo.png b/logo.png
Binary files a/logo.png and b/logo.png differ
";

#[test]
fn a_diff_numbers_each_line_of_its_hunks() {
    let view = parse(DIFF);
    let file = &view.files[0];
    assert_eq!(
        (file.path.as_str(), file.added, file.removed),
        ("src/lib.rs", 2, 1)
    );
    let lines: Vec<_> = (file.hunks[0].lines.iter())
        .map(|line| (line.kind, line.old, line.new, line.text.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            (LineKind::Context, Some(3), Some(3), "keep"),
            (LineKind::Removed, Some(4), None, "old"),
            (LineKind::Added, None, Some(4), "new"),
            (LineKind::Added, None, Some(5), "added"),
        ]
    );
}

#[test]
fn a_diff_reads_renames_and_binary_files() {
    let view = parse(DIFF);
    let renamed = &view.files[1];
    assert_eq!(
        (renamed.path.as_str(), renamed.old_path.as_deref()),
        ("new.rs", Some("old.rs"))
    );
    assert!(view.files[2].binary);
    assert_eq!(view.summary, "3 files, +2 −1");
}

#[test]
fn an_empty_diff_has_no_files() {
    assert_eq!(parse("").summary, "0 files, +0 −0");
}

#[test]
fn quoted_paths_are_read_as_their_bytes() {
    let diff = "\
diff --git \"a/\\303\\251t\\303\\251.txt\" \"b/\\303\\251t\\303\\251.txt\"
@@ -1 +1 @@
-a
+b
diff --git a/plain b/with \"quote\"
diff --git \"a/tab\\there\" \"b/new name\"
rename from \"tab\\there\"
rename to new name
";
    let paths: Vec<_> = (parse(diff).files.into_iter())
        .map(|file| (file.path, file.old_path))
        .collect();
    assert_eq!(
        paths,
        [
            ("été.txt".to_owned(), None),
            ("with \"quote\"".to_owned(), None),
            ("new name".to_owned(), Some("tab\there".to_owned())),
        ]
    );
}

#[test]
fn a_path_that_holds_the_separator_is_read_whole() {
    let diff = "\
diff --git a/a b/x b/a b/x
index 1111111..2222222 100644
--- a/a b/x\t
+++ b/a b/x\t
@@ -1 +1 @@
-a
+b
diff --git a/c b/y b/c b/y
old mode 100644
new mode 100755
";
    let paths: Vec<_> = parse(diff)
        .files
        .into_iter()
        .map(|file| file.path)
        .collect();
    assert_eq!(paths, ["a b/x", "c b/y"]);
}
