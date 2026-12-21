use super::*;
use crate::refusal::{Reason, Refusal};

#[test]
fn only_a_stopped_agent_asks_whether_to_resume_or_replace_it() {
    let stopped: anyhow::Error = Refusal::new(Reason::StoppedAgent, "stopped").into();
    assert!(asks_about_stopped(&stopped, true));
    assert!(!asks_about_stopped(&stopped, false));
    let other: anyhow::Error = Refusal::new(Reason::NotFound, "gone").into();
    assert!(!asks_about_stopped(&other, true));
}

#[test]
fn the_checks_take_only_a_named_parent() {
    let launch = Launch {
        parent: Some("3".parse().unwrap()),
        ..Launch::default()
    };
    assert_eq!(as_named(&launch, true).parent, launch.parent);
    assert_eq!(as_named(&launch, false).parent, None);
}
