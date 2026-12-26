use super::*;

#[test]
fn plans_and_results_label_the_estimated_savings() {
    let reset = OutputOutcome::Reset { bytes: 123 };
    assert_eq!(
        line(&reset, true),
        "Would reset outputs (estimated savings of 123 bytes)"
    );
    assert_eq!(
        line(&reset, false),
        "Reset outputs (estimated savings of 123 bytes)"
    );
    assert_eq!(
        line(&OutputOutcome::Failed("disk full".into()), false),
        "Output cleanup failed (disk full)"
    );
}

#[test]
fn skips_name_the_blocker() {
    use OutputSkip::*;
    for (reason, detail) in [
        (Execution("cargo".into()), "cargo"),
        (NoSnapshot, "no warmed snapshot"),
        (
            Settings(vec!["build".into(), "tracks_env".into()]),
            "build, tracks_env",
        ),
        (
            DependencyInput("yarn.lock".into()),
            "dependency input yarn.lock",
        ),
        (Tracked("target".into()), "target holds a tracked file"),
        (Filesystem("out".into()), "out is on another filesystem"),
        (NothingToGain, "nothing to gain"),
        (NoWorktree, "no worktree"),
        (NotReady, "not ready"),
    ] {
        let text = line(&OutputOutcome::Skipped(reason), true);
        assert!(text.contains(detail), "{text}");
    }
}

#[test]
fn a_space_with_several_caches_to_reset_is_one_choice_of_their_savings() {
    use shoal_protocol::cleanup::OutputCleanup;
    let row = |id: &str, cache: &str, bytes| OutputCleanup {
        id: id.into(),
        space: id.into(),
        cache: Some(cache.into()),
        outcome: OutputOutcome::Reset { bytes },
    };
    let skipped = OutputCleanup {
        outcome: OutputOutcome::Skipped(OutputSkip::NoSnapshot),
        ..row("web", "go", 0)
    };
    let cleanup = ManualCleanup {
        outputs: vec![
            row("web", "target", 100),
            row("web", "node", 20),
            skipped,
            row("api", "target", 5),
        ],
        ..ManualCleanup::default()
    };

    let choices: Vec<String> = choices(&cleanup).map(|(_, label)| label).collect();

    assert_eq!(
        choices,
        [
            "outputs    api (api)  estimated savings of 5 bytes",
            "outputs    web (web)  estimated savings of 120 bytes",
        ]
    );
}
