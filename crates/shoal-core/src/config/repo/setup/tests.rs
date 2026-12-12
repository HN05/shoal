use super::*;

fn seed(command: Option<&str>) -> Seed {
    Seed {
        command: command.map(str::to_owned),
        ..Seed::default()
    }
}

#[test]
fn a_seed_builds_from_its_own_command_or_a_preset_with_seed_commands() {
    assert!(seed(Some("scripts/seed")).builds(&[]));
    assert!(seed(None).builds(&[Preset::Cargo]));
    assert!(!seed(None).builds(&[Preset::Xcode]));
    assert!(!seed(None).builds(&[]));
}
