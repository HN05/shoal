use shoal_protocol::config::check::FileLayer;

use super::*;

fn file(layer: FileLayer, path: &str, outcome: Outcome) -> FileCheck {
    FileCheck {
        layer,
        path: path.into(),
        outcome,
    }
}

#[test]
fn each_file_shows_its_outcome_and_an_error_below_it() {
    let check = ConfigCheck {
        files: vec![
            file(
                FileLayer::SharedConfig,
                "/shared/config.toml",
                Outcome::Valid,
            ),
            file(
                FileLayer::GlobalConfig,
                "/config.toml",
                Outcome::Invalid {
                    error: "line 2\nunknown field `x`".into(),
                },
            ),
            file(FileLayer::WorktreeFile, "/w/.shoal.toml", Outcome::Valid),
        ],
        combined: Some(Outcome::Unchecked),
    };
    let rendered = render(&check, Palette::stdout(true));
    let lines: Vec<&str> = rendered.lines().collect();
    assert_eq!(lines.len(), 6, "{rendered}");
    assert_eq!(
        lines[..5],
        [
            "valid shared config: /shared/config.toml",
            "invalid global config: /config.toml",
            "    line 2",
            "    unknown field `x`",
            "valid worktree file: /w/.shoal.toml",
        ],
        "{rendered}"
    );
    assert!(lines[5].starts_with("unchecked "), "{rendered}");
}

#[test]
fn a_check_without_repository_files_shows_no_combination() {
    let check = ConfigCheck {
        files: vec![file(
            FileLayer::GlobalConfig,
            "/config.toml",
            Outcome::Valid,
        )],
        combined: None,
    };
    let rendered = render(&check, Palette::stdout(true));
    assert_eq!(
        rendered.lines().collect::<Vec<_>>(),
        ["valid global config: /config.toml"],
        "{rendered}"
    );
}
