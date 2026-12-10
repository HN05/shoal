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
