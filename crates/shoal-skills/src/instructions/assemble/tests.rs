use super::*;

fn files(entries: &[(&str, &str)]) -> Files {
    (entries.iter())
        .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
        .collect()
}

fn lineages() -> BTreeMap<String, Vec<String>> {
    [
        ("claude", &["claude"][..]),
        ("claude-direct", &["claude-direct", "claude"][..]),
        ("codex", &["codex"][..]),
    ]
    .into_iter()
    .map(|(tool, lineage)| {
        let lineage = lineage.iter().map(|name| (*name).to_owned()).collect();
        (tool.to_owned(), lineage)
    })
    .collect()
}

fn text(text: &str) -> Wanted {
    Wanted::Text(text.to_owned())
}

#[test]
fn each_tool_gets_every_tools_file_then_its_nearest_own_file() {
    let assembly = assemble(
        &files(&[
            ("all", "Be brief.\n"),
            ("claude-shared", "Use the memory rule.\n"),
            ("claude", "@claude-shared.md\nClaude only.\n"),
            ("claude-direct", "@claude-shared.md\nDirect only.\n"),
        ]),
        &lineages(),
    );
    assert_eq!(
        assembly.tools["claude"],
        text("Be brief.\n\nUse the memory rule.\nClaude only.")
    );
    assert_eq!(
        assembly.tools["claude-direct"],
        text("Be brief.\n\nUse the memory rule.\nDirect only.")
    );
    assert_eq!(assembly.tools["codex"], text("Be brief."));
    assert_eq!(assembly.unused, Vec::<String>::new());
}

#[test]
fn a_profile_without_its_own_file_takes_its_bases() {
    let assembly = assemble(&files(&[("claude", "Claude only.")]), &lineages());
    assert_eq!(assembly.tools["claude-direct"], text("Claude only."));
    assert_eq!(assembly.tools["codex"], Wanted::Nothing);
}

#[test]
fn an_empty_own_file_leaves_only_every_tools_file() {
    let assembly = assemble(
        &files(&[
            ("all", "Be brief."),
            ("claude", "Claude only."),
            ("claude-direct", ""),
        ]),
        &lineages(),
    );
    assert_eq!(assembly.tools["claude-direct"], text("Be brief."));
}

#[test]
fn other_at_lines_stay_as_written() {
    let assembly = assemble(
        &files(&[("all", "@~/notes/rules.md\n@missing.md\n@all.md.bak\n")]),
        &lineages(),
    );
    assert_eq!(
        assembly.every_tool,
        text("@~/notes/rules.md\n@missing.md\n@all.md.bak")
    );
}

#[test]
fn includes_expand_recursively() {
    let assembly = assemble(
        &files(&[("all", "@a.md\nend"), ("a", "@b.md\na"), ("b", "b")]),
        &lineages(),
    );
    assert_eq!(assembly.every_tool, text("b\na\nend"));
}

#[test]
fn a_cycle_keeps_the_section_of_each_tool_it_reaches() {
    let assembly = assemble(
        &files(&[
            ("all", "Be brief."),
            ("claude", "@loop.md"),
            ("loop", "@claude.md"),
        ]),
        &lineages(),
    );
    assert_eq!(assembly.tools["claude"], Wanted::Kept);
    assert_eq!(assembly.tools["claude-direct"], Wanted::Kept);
    assert_eq!(assembly.tools["codex"], text("Be brief."));
    assert_eq!(
        assembly.cycles,
        BTreeSet::from([vec![
            "claude".to_owned(),
            "loop".to_owned(),
            "claude".to_owned()
        ]])
    );
}

#[test]
fn a_file_that_matches_no_tool_and_no_used_file_includes_is_unused() {
    let assembly = assemble(
        &files(&[
            ("all", "@shared.md"),
            ("shared", "Shared."),
            ("cluade", "@orphan-part.md"),
            ("orphan-part", "Part."),
        ]),
        &lineages(),
    );
    assert_eq!(assembly.unused, ["cluade", "orphan-part"]);
}
