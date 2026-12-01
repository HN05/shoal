use shoal_schedule::placement::snapshot::Lifetime;

use super::*;

#[test]
fn a_no_agent_skip_names_the_start_s_agent_tool() {
    let skipped = |name: &str, why| Skipped {
        name: name.into(),
        why,
    };
    let decision = Decision {
        machine: "laptop".into(),
        name: "laptop".into(),
        reason: Reason::Caller {
            lifetime: Lifetime::Lasting,
        },
        policy: Policy::Balanced,
        unanswered: None,
        skipped: vec![
            skipped("hub", SkippedBy::NoAgent),
            skipped("desk", SkippedBy::Away),
        ],
        agent: Some("claude".into()),
        waits: false,
    };
    let missing: Vec<_> = decision.missing_agents().collect();
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert_eq!(missing[0].0, "hub");
    assert!(missing[0].1.contains("claude"), "{}", missing[0].1);
}
