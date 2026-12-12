use crate::model::SpaceRef;
use crate::pressure::PressureReading;
use crate::runs::{CommandStop, Displacer, DisplacingWork};

/// A stop for each cause, with each kind of displacing work, of a space and
/// of none.
pub fn samples() -> Vec<CommandStop> {
    let space: SpaceRef = serde_json::from_value(serde_json::json!({
        "id": "s2", "name": "fix-login", "worktree": {"branch": "fix-login"},
    }))
    .unwrap();
    let displaced = |work, space| CommandStop::Displaced {
        by: Some(Displacer { work, space }),
    };
    vec![
        CommandStop::Protection {
            reading: super::pressure::IN_USE,
        },
        CommandStop::Protection {
            reading: super::pressure::FULL_STALL,
        },
        CommandStop::Protection {
            reading: PressureReading::CriticalLevel,
        },
        displaced(DisplacingWork::Agent, Some(space.clone())),
        displaced(DisplacingWork::CiJob, None),
        displaced(DisplacingWork::Command, Some(space.clone())),
        displaced(DisplacingWork::SeedBuild, Some(space)),
        CommandStop::Displaced { by: None },
        CommandStop::LongPause,
    ]
}
