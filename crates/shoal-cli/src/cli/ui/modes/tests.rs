use super::*;
use crate::model::SpaceKind;

/// Each entry's mode and the space its label names.
fn listed(options: &[ModeOption]) -> Vec<(String, String)> {
    mode_entries(options, Palette::stdout(true))
        .into_iter()
        .map(|(id, label)| {
            let space = label.trim_start_matches(id.as_str()).trim().to_owned();
            (id, space)
        })
        .collect()
}

#[test]
fn the_mode_picker_names_the_space_each_mode_starts() {
    let option = |name: &str, kind, repository| ModeOption {
        name: name.into(),
        kind,
        repository,
    };
    let options = [
        option("worker", SpaceKind::Workspace, true),
        option("plan", SpaceKind::Chat, true),
        option("orchestrate", SpaceKind::Chat, false),
    ];
    let pair = |mode: &str, space: &str| (mode.to_owned(), space.to_owned());
    assert_eq!(
        listed(&options),
        [
            pair("worker", "workspace"),
            pair("plan", "chat"),
            pair("orchestrate", "master")
        ]
    );
}
