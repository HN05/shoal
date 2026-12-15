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

#[test]
fn inline_credentials_are_redacted_before_diagnostics_are_serialized() -> anyhow::Result<()> {
    let token = "private-token-for-diagnostic-test";
    let text = format!(
        "machine.forges = {{ 'forge.example' = {{ user_token = '{token}', unknown = true }} }}\n"
    );
    let start = text
        .find("unknown")
        .ok_or_else(|| anyhow::anyhow!("missing key"))?;
    let diagnostic = diagnostic(
        Path::new("config.toml"),
        &text,
        vec!["machine".into(), "forges".into()],
        Some(start..start + 7),
        format!("unknown setting near {token}"),
    );
    let encoded = serde_json::to_string(&diagnostic)?;
    assert!(!encoded.contains(token), "{encoded}");
    let report = diagnostic.report();
    assert!(report.contains("user_token = ****"), "{report}");
    assert!(report.contains("unknown ="), "{report}");
    Ok(())
}

#[test]
fn redaction_keeps_carets_aligned_after_unicode_credentials() -> anyhow::Result<()> {
    let text = "machine.forges = { 'forge.example' = { user_token = 'sëcret', unknown = true } }\n";
    let start = text
        .find("unknown")
        .ok_or_else(|| anyhow::anyhow!("missing key"))?;
    let diagnostic = diagnostic(
        Path::new("config.toml"),
        text,
        Vec::new(),
        Some(start..start + 7),
        "unknown field".into(),
    );
    let excerpt = diagnostic
        .source_excerpt
        .ok_or_else(|| anyhow::anyhow!("missing excerpt"))?;
    let source = excerpt
        .lines()
        .find(|line| line.starts_with("1 | "))
        .ok_or_else(|| anyhow::anyhow!("missing source line"))?;
    let marker = excerpt
        .lines()
        .find(|line| line.contains('^'))
        .ok_or_else(|| anyhow::anyhow!("missing marker"))?;
    assert_eq!(source.find("unknown"), marker.find('^'), "{excerpt}");
    assert!(!excerpt.contains("sëcret"), "{excerpt}");
    Ok(())
}

#[test]
fn malformed_toml_omits_excerpts_when_credentials_cannot_be_identified() {
    let text = "user_token = 'malformed-private-token'\n[broken\n";
    let diagnostic = diagnostic(
        Path::new("config.toml"),
        text,
        Vec::new(),
        Some(40..40),
        "missing closing bracket".into(),
    );
    assert!(diagnostic.source_excerpt.is_none(), "{diagnostic:?}");
    let report = diagnostic.report();
    assert!(!report.contains("malformed-private-token"), "{report}");
    assert!(report.contains("column"), "{report}");
}

#[test]
fn credential_containers_redact_values_even_under_unknown_keys() -> anyhow::Result<()> {
    let token = "private-container-token";
    for text in [
        format!("machine.forges = {{ 'example' = {{ user_tokne = '{token}', unknown = true }} }}"),
        format!("[secrets.HOOK]\nvalue = {{ cmd = ['printf', '{token}'] }}\nunknown = true\n"),
        format!(
            "[secrets]\ntype = '{token}'\nsignature = '{token}'\nsame_as = '{token}'\nunknown = true\n"
        ),
        format!("[agents]\nenv = {{ AUTH = '{token}' }}\nunknown = true\n"),
        format!("machine.gateway.provider = {{ client_secret = '{token}', unknown = true }}"),
        format!("machine.proxies = {{ local = {{ key = '{token}', unknown = true }} }}"),
    ] {
        let start = text
            .find("unknown")
            .ok_or_else(|| anyhow::anyhow!("missing key"))?;
        let diagnostic = diagnostic(
            Path::new("config.toml"),
            &text,
            Vec::new(),
            Some(start..start + 7),
            format!("unknown field near {token}"),
        );
        let encoded = serde_json::to_string(&diagnostic)?;
        assert!(!encoded.contains(token), "{encoded}");
    }
    Ok(())
}

#[test]
fn public_credential_metadata_does_not_remove_reference_names_or_enum_choices() {
    let text = "machine.forges = { example = { type = 'forgejo' } }\n\
                [triggers.hook]\nsecret = 'HOOK'\nsignature = 'forgejo'\n";
    let reason = "HOOK needs a secret; signature takes forgejo, github or hmac-sha256";
    let diagnostic = diagnostic(
        Path::new("config.toml"),
        text,
        vec!["triggers".into()],
        Some(0..7),
        reason.into(),
    );
    assert_eq!(diagnostic.reason, reason);
}
