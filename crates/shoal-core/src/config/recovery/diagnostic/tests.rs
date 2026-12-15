use super::*;

#[test]
fn reports_show_the_original_line_and_highlight_the_ignored_setting() -> anyhow::Result<()> {
    let text = "# café\n[sleep]\nenabled = 'no'\n";
    let start = text
        .find("enabled")
        .ok_or_else(|| anyhow::anyhow!("missing key"))?;
    let diagnostic = diagnostic(
        Path::new("shared/config.toml"),
        text,
        vec!["sleep".into(), "enabled".into()],
        Some(start..start + "enabled".len()),
        "expected a boolean".into(),
    );
    let report = diagnostic.report();
    for expected in [
        "ignored sleep.enabled",
        "shared/config.toml",
        "line 3, column 1",
        "3 | enabled = 'no'",
        "| ^^^^^^^",
        "expected a boolean",
    ] {
        assert!(report.contains(expected), "{report}");
    }
    assert!(!report.contains("Lower layers"), "{report}");
    Ok(())
}

#[test]
fn reports_without_a_source_position_still_name_the_file_and_reason() {
    let diagnostic = diagnostic(
        Path::new("modes/review.md"),
        "",
        Vec::new(),
        None,
        "the mode is built in".into(),
    );
    let report = diagnostic.report();
    assert!(report.contains("modes/review.md"), "{report}");
    assert!(report.contains("the mode is built in"), "{report}");
    assert!(!report.contains("column"), "{report}");
}
