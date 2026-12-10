use super::*;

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
    let option = |name: &str, worktree, repository| ModeOption {
        name: name.into(),
        worktree,
        repository,
    };
    let options = [
        option("worker", true, true),
        option("plan", false, true),
        option("orchestrate", false, false),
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

#[test]
fn a_lone_mode_is_taken_without_a_picker() {
    let home = tempfile::tempdir().unwrap();
    let ctx = Context::new(
        crate::paths::Paths::for_test(home.path()),
        Default::default(),
        true,
    );
    let plan = ModeOption {
        name: "plan".into(),
        worktree: false,
        repository: true,
    };
    assert_eq!(
        pick_mode(&ctx, std::slice::from_ref(&plan)).unwrap(),
        ModeName::from("plan")
    );
}
