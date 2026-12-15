use super::*;

fn skipped(file: &str, setting: &[&str]) -> Diagnostic {
    Diagnostic {
        file: file.into(),
        setting: setting.iter().map(|key| (*key).to_owned()).collect(),
        line: None,
        column: None,
        reason: "invalid setting".into(),
        source_excerpt: None,
    }
}

#[test]
fn ignored_release_hooks_and_their_containing_sections_refuse_release() {
    let files = [PathBuf::from("config.toml")];
    for setting in [vec![], vec!["hooks"], vec!["hooks", "pre_resource_release"]] {
        let diagnostic = skipped("config.toml", &setting);
        let result = ensure_readable(HookKind::PreResourceRelease, None, &[diagnostic], &files);
        assert!(result.is_err(), "{setting:?}: {result:?}");
    }
}

#[test]
fn unrelated_errors_and_template_files_do_not_block_release() {
    let diagnostics = [
        skipped("config.toml", &["setup", "cmd"]),
        skipped("modes/review.md", &[]),
    ];
    let files = [PathBuf::from("config.toml")];
    assert!(ensure_readable(HookKind::PreResourceRelease, None, &diagnostics, &files).is_ok());
}

#[test]
fn ordinary_hooks_still_use_fallback_when_their_file_is_ignored() {
    let diagnostic = skipped("config.toml", &[]);
    let files = [PathBuf::from("config.toml")];
    assert!(ensure_readable(HookKind::PreRemove, Some("rejected"), &[diagnostic], &files).is_ok());
}
