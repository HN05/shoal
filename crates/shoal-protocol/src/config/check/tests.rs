use super::*;

fn file(layer: FileLayer, outcome: Outcome) -> FileCheck {
    FileCheck {
        layer,
        path: PathBuf::from("/config.toml"),
        outcome,
    }
}

#[test]
fn a_check_is_valid_only_when_every_file_and_the_combination_are() {
    let valid = file(FileLayer::GlobalConfig, Outcome::Valid);
    let invalid = Outcome::Invalid {
        error: "unknown field".into(),
    };
    let check = |files: Vec<FileCheck>, combined| ConfigCheck { files, combined };
    assert!(check(vec![valid.clone()], None).is_valid());
    assert!(check(vec![valid.clone()], Some(Outcome::Valid)).is_valid());
    assert!(!check(vec![valid.clone()], Some(invalid.clone())).is_valid());
    assert!(!check(vec![valid.clone()], Some(Outcome::Unchecked)).is_valid());
    assert!(!check(vec![file(FileLayer::SharedConfig, invalid)], None).is_valid());
}

#[test]
fn a_file_check_carries_its_outcome_beside_its_layer() {
    let check = file(
        FileLayer::WorktreeFile,
        Outcome::Invalid {
            error: "bad".into(),
        },
    );
    assert_eq!(
        serde_json::to_value(&check).unwrap(),
        serde_json::json!({
            "layer": "worktree_file",
            "path": "/config.toml",
            "outcome": "invalid",
            "error": "bad",
        })
    );
}
