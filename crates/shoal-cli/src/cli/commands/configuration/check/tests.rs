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
            file(FileLayer::SharedConfig, "/shared.toml", Outcome::Valid),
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
    assert_eq!(
        render(&check, Palette::stdout(true)),
        "valid shared config: /shared.toml\n\
         invalid global config: /config.toml\n    line 2\n    unknown field `x`\n\
         valid worktree file: /w/.shoal.toml\n\
         unchecked the repository config over the global config \
         (it combines with an invalid file)\n"
    );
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
    assert_eq!(
        render(&check, Palette::stdout(true)),
        "valid global config: /config.toml\n"
    );
}
