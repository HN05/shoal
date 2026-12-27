use super::{ModeName, ensure_startable};

#[test]
fn no_agent_starts_in_the_root_or_system_mode() {
    for mode in [ModeName::ROOT, ModeName::SYSTEM] {
        assert!(ensure_startable(&mode).is_err(), "{mode}");
    }
    for mode in [ModeName::CHAT, ModeName::CONFIGURE, "setup".into()] {
        assert!(ensure_startable(&mode).is_ok(), "{mode}");
    }
}

#[test]
fn config_may_change_the_configure_mode_and_define_a_setup_mode() {
    let layer = crate::config::repo::parse(
        "[modes.configure]\nweight = 'heavy'\n[modes.setup]\nworktree = false\n",
    )
    .unwrap();
    super::validate(&layer).unwrap();
}

#[test]
fn config_changes_only_the_agents_of_the_review_mode() {
    let refused = crate::config::repo::parse("[modes.review]\nweight = 'heavy'\n")
        .and_then(|layer| super::validate(&layer))
        .unwrap_err();
    assert!(
        format!("{refused:#}").contains("mode review is built in"),
        "{refused:#}"
    );
    assert!(ensure_startable(&ModeName::REVIEW).is_ok());
    let agents = "[modes.review.agents]\nranking = ['codex']\navoid_parent_family = false\n";
    let layer = crate::config::repo::parse(agents).unwrap();
    super::validate(&layer).unwrap();
}

#[test]
fn the_worker_always_starts_on_a_branch() {
    let refused = crate::config::repo::parse("[modes.worker]\nbranch = false\n")
        .and_then(|layer| super::validate(&layer))
        .unwrap_err();
    assert!(
        format!("{refused:#}").contains("modes.worker.branch must be true"),
        "{refused:#}"
    );
    let inspect = crate::config::repo::parse("[modes.inspect]\nbranch = false\n").unwrap();
    super::validate(&inspect).unwrap();
}

#[test]
fn only_the_modes_that_read_code_take_no_build_outputs() {
    use super::BuildOutputs;
    use crate::config::{Config, repo::ConfigLayers};
    let outputs = |repository: &str, name: &str| {
        let layers = ConfigLayers {
            worktree_file: crate::config::repo::parse(repository).unwrap(),
            ..Default::default()
        };
        let settings = Config::default().resolve(&layers).unwrap();
        settings.modes[name].outputs()
    };
    let modes = "[modes.notes]\nbranch = false\nbuilds = false\n\
                 [modes.inspect]\nbranch = false\n";
    for name in ["review", "audit", "plan", "notes"] {
        assert_eq!(outputs(modes, name), BuildOutputs::Unused, "{name}");
    }
    // A workspace at a commit builds unless its mode says otherwise.
    for name in ["worker", "inspect"] {
        assert_eq!(outputs(modes, name), BuildOutputs::Seeded, "{name}");
    }
    let building = "[modes.plan]\nbuilds = true\n";
    assert_eq!(outputs(building, "plan"), BuildOutputs::Seeded);
}
