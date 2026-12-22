//! Agent settings that take every part of their shape, for the samples of
//! the records and outputs that hold them.
use crate::agent::Agent;
use crate::agent_tiers::{AgentTier, AgentTiers, ProfileSwitch, SpaceAgentSettings};

/// Tiers of a list of equal profiles and of a profile alone.
pub fn tiers() -> AgentTiers {
    let agent = |name: &str| Agent::unchecked(name.to_owned());
    AgentTiers::new(vec![
        AgentTier::new(vec![agent("claude-work"), agent("codex")]),
        AgentTier::new(vec![agent("sonnet")]),
    ])
}

/// Settings with tiers alone, a switch alone, and each switch beside tiers.
pub fn settings() -> Vec<SpaceAgentSettings> {
    let switched = |switch| SpaceAgentSettings {
        tiers: Some(tiers()),
        switch: Some(switch),
    };
    vec![
        SpaceAgentSettings {
            tiers: Some(tiers()),
            switch: None,
        },
        SpaceAgentSettings {
            tiers: None,
            switch: Some(ProfileSwitch::Harness),
        },
        switched(ProfileSwitch::Any),
        switched(ProfileSwitch::Harness),
        switched(ProfileSwitch::Off),
    ]
}
