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
        (Process("bash (PID 12)".into()), "bash (PID 12)"),
        (NoSnapshot, "no seed snapshot"),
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
