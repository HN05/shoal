use super::*;

const PATCH: &str = "\
diff --git a/src/a.rs b/src/a.rs
--- a/src/a.rs
+++ b/src/a.rs
@@ -1 +1 @@
-old
+new
diff --git a/old.rs b/src/b.rs
similarity index 90%
diff --git a/c.rs b/c.rs
new file mode 100644
";

#[test]
fn a_page_holds_whole_files_and_names_where_the_next_starts() {
    let page = DiffPage::of(PATCH, None, 2);
    let paths: Vec<&str> = page.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["src/a.rs", "src/b.rs"]);
    assert!(page.files[0].patch.ends_with("+new\n"), "{page:?}");
    assert_eq!((page.total, page.next.as_deref()), (3, Some("src/b.rs")));
}

#[test]
fn the_page_after_a_file_starts_with_the_next_one_and_the_last_names_none() {
    let page = DiffPage::of(PATCH, Some("src/b.rs"), 2);
    assert_eq!(page.files[0].path, "c.rs");
    assert_eq!(page.next, None);
}

#[test]
fn a_quoted_path_reads_as_the_file_s_name_and_pages_after_it() {
    let patch = "\
diff --git \"a/caf\\303\\251.rs\" \"b/caf\\303\\251.rs\"
--- \"a/caf\\303\\251.rs\"
+++ \"b/caf\\303\\251.rs\"
@@ -1 +1 @@
-old
+new
diff --git a/z.rs b/z.rs
--- a/z.rs
+++ b/z.rs
";
    let page = DiffPage::of(patch, None, 1);
    assert_eq!(page.files[0].path, "café.rs");
    let next = DiffPage::of(patch, Some("café.rs"), 1);
    assert_eq!(next.files[0].path, "z.rs");
}

#[test]
fn a_name_holding_b_slash_and_a_deletion_keep_their_whole_paths() {
    let patch = "\
diff --git a/x b/y.rs b/x b/y.rs
new file mode 100644
diff --git a/gone.rs b/gone.rs
deleted file mode 100644
--- a/gone.rs
+++ /dev/null
";
    let paths: Vec<String> = DiffPage::of(patch, None, 5)
        .files
        .into_iter()
        .map(|file| file.path)
        .collect();
    assert_eq!(paths, ["x b/y.rs", "gone.rs"]);
}

#[test]
fn a_path_git_writes_twice_is_one_file_the_cursor_passes() {
    let patch = "\
diff --git a/link b/link
deleted file mode 100644
--- a/link
+++ /dev/null
diff --git a/link b/link
new file mode 120000
--- /dev/null
+++ b/link
diff --git a/next.rs b/next.rs
--- a/next.rs
+++ b/next.rs
";
    let first = DiffPage::of(patch, None, 1);
    assert_eq!((first.files[0].path.as_str(), first.total), ("link", 2));
    assert!(first.files[0].patch.contains("new file mode"), "{first:?}");
    let next = DiffPage::of(patch, first.next.as_deref(), 1);
    assert_eq!(next.files[0].path, "next.rs");
}

#[test]
fn a_name_ending_in_a_space_keeps_it() {
    let patch = "diff --git a/notes  b/notes \n--- a/notes \t\n+++ b/notes \t\n";
    assert_eq!(DiffPage::of(patch, None, 1).files[0].path, "notes ");
}

#[test]
fn a_name_holding_a_space_drops_the_tab_git_ends_its_line_with() {
    let patch = "\
diff --git a/gone file.rs b/gone file.rs
deleted file mode 100644
--- a/gone file.rs\t
+++ /dev/null
diff --git a/my file.rs b/my file.rs
--- a/my file.rs\t
+++ b/my file.rs\t
";
    let paths: Vec<String> = (DiffPage::of(patch, None, 5).files.into_iter())
        .map(|file| file.path)
        .collect();
    assert_eq!(paths, ["gone file.rs", "my file.rs"]);
}
