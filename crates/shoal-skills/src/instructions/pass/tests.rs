use super::*;
use crate::instructions::assemble::Assembly;

const LOCATION: &str = "https://example.com/rules";

fn assembly(tools: &[(&str, Wanted)], every_tool: Wanted) -> Option<Assembly> {
    Some(Assembly {
        tools: (tools.iter())
            .map(|(tool, wanted)| ((*tool).to_owned(), wanted.clone()))
            .collect(),
        every_tool,
        ..Assembly::default()
    })
}

fn supplied(source: &str, assembly: Option<Assembly>) -> Supplied {
    Supplied {
        source: source.to_owned(),
        location: LOCATION.to_owned(),
        assembly,
    }
}

fn text(text: &str) -> Wanted {
    Wanted::Text(text.to_owned())
}

fn file(path: PathBuf, home: &Path) -> InstructionsFile {
    InstructionsFile {
        path,
        homes: vec![home.to_owned()],
    }
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn a_tools_file_gets_its_section_above_the_users_text() {
    let home = tempfile::tempdir().unwrap();
    let claude = home.path().join(".claude");
    fs::create_dir(&claude).unwrap();
    fs::write(claude.join("CLAUDE.md"), "# Mine\n").unwrap();
    let files = BTreeMap::from([("claude".to_owned(), file(claude.join("CLAUDE.md"), &claude))]);
    let sources = [supplied(
        "personal",
        assembly(&[("claude", text("Be brief."))], text("Be brief.")),
    )];
    let outcome = write(files, &sources, &Reach::Anywhere, None);
    assert_eq!(outcome, Outcome::default());
    assert_eq!(
        read(&claude.join("CLAUDE.md")),
        format!(
            "{}\n# Mine\n",
            section::section("personal", LOCATION, "Be brief.")
        )
    );
}

#[test]
fn a_tool_whose_config_home_is_missing_gets_no_file() {
    let home = tempfile::tempdir().unwrap();
    let codex = home.path().join(".codex");
    let files = BTreeMap::from([("codex".to_owned(), file(codex.join("AGENTS.md"), &codex))]);
    let sources = [supplied(
        "personal",
        assembly(&[("codex", text("A"))], text("A")),
    )];
    write(files, &sources, &Reach::Anywhere, None);
    assert!(!codex.exists());
}

#[test]
fn linked_files_with_different_texts_hold_every_tools_file_only() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path();
    fs::write(path.join("AGENTS.md"), "").unwrap();
    std::os::unix::fs::symlink(path.join("AGENTS.md"), path.join("CLAUDE.md")).unwrap();
    let files = BTreeMap::from([
        ("claude".to_owned(), file(path.join("CLAUDE.md"), path)),
        ("codex".to_owned(), file(path.join("AGENTS.md"), path)),
    ]);
    let sources = [supplied(
        "personal",
        assembly(
            &[("claude", text("All\n\nClaude")), ("codex", text("All"))],
            text("All"),
        ),
    )];
    let outcome = write(files, &sources, &Reach::Anywhere, None);
    let real = fs::canonicalize(path.join("AGENTS.md")).unwrap();
    assert_eq!(
        outcome.conflicts,
        [Conflict {
            file: real,
            source: "personal".into(),
            tools: vec!["claude".into(), "codex".into()],
        }]
    );
    assert_eq!(
        read(&path.join("AGENTS.md")),
        section::section("personal", LOCATION, "All")
    );
}

#[test]
fn an_unread_source_keeps_its_section_and_a_removed_one_loses_it() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("CLAUDE.md");
    let before = format!(
        "{}\n{}\nMine\n",
        section::section("gone", LOCATION, "Old"),
        section::section("unread", LOCATION, "Kept")
    );
    fs::write(&path, &before).unwrap();
    let files = BTreeMap::from([("claude".to_owned(), file(path.clone(), home.path()))]);
    write(files, &[supplied("unread", None)], &Reach::Anywhere, None);
    assert_eq!(
        read(&path),
        format!("{}\nMine\n", section::section("unread", LOCATION, "Kept"))
    );
}

#[test]
fn a_file_with_a_broken_marker_stays_as_it_is() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("CLAUDE.md");
    let broken = "<!-- shoal:personal start -->\nMine\n";
    fs::write(&path, broken).unwrap();
    let files = BTreeMap::from([("claude".to_owned(), file(path.clone(), home.path()))]);
    let sources = [supplied(
        "personal",
        assembly(&[("claude", text("A"))], text("A")),
    )];
    let outcome = write(files, &sources, &Reach::Anywhere, None);
    assert_eq!(outcome.failures.len(), 1, "{outcome:?}");
    assert_eq!(read(&path), broken);
}

#[test]
fn a_file_outside_reach_is_left_alone() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("CLAUDE.md");
    let files = BTreeMap::from([("claude".to_owned(), file(path.clone(), home.path()))]);
    let sources = [supplied(
        "personal",
        assembly(&[("claude", text("A"))], text("A")),
    )];
    write(files, &sources, &Reach::Nowhere, None);
    assert!(!path.exists());
}
