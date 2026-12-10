use super::{ModeName, defining, ensure_startable};
use crate::model::ModeSpace;

#[test]
fn config_may_change_the_configure_mode() {
    let layer = crate::config::repo::parse("[modes.configure]\nweight = 'heavy'\n").unwrap();
    super::validate(&layer).unwrap();
}

#[test]
fn a_setup_takes_the_definition_of_its_base_mode() {
    let chat = ModeSpace {
        worktree: false,
        repository: false,
    };
    let setup = |space| defining(&ModeName::SETUP, space).unwrap();
    assert_eq!(setup(ModeSpace::WORKSPACE), ModeName::DEFAULT);
    assert_eq!(setup(chat), ModeName::ORCHESTRATE);
    assert_eq!(defining(&ModeName::PLAN, chat).unwrap(), ModeName::PLAN);
}

#[test]
fn no_agent_starts_in_the_setup_root_or_system_mode_on_its_own() {
    for mode in [ModeName::SETUP, ModeName::ROOT, ModeName::SYSTEM] {
        assert!(ensure_startable(&mode).is_err(), "{mode}");
    }
    assert!(ensure_startable(&ModeName::CHAT).is_ok());
}

#[test]
fn config_cannot_change_the_review_mode() {
    let refused = crate::config::repo::parse("[modes.review]\nweight = 'heavy'\n")
        .and_then(|layer| super::validate(&layer))
        .unwrap_err();
    assert!(
        format!("{refused:#}").contains("mode review is built in"),
        "{refused:#}"
    );
    assert!(ensure_startable(&ModeName::REVIEW).is_ok());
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
