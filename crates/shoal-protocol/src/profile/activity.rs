//! What the current profiling unit is doing and which space it acts for.
use super::UnitWaits;
use crate::slow_units::UnitKind;
use shoal_ids::space_ids::SpaceId;
use std::sync::{Arc, OnceLock};

/// Only operation names can be shown across scopes. The space is for
/// filtering the wait itself.
#[derive(Clone)]
pub struct Activity {
    pub kind: UnitKind,
    pub subject: String,
    pub named: Option<SpaceId>,
    pub learned: ActsFor,
    pub waits: UnitWaits,
}

impl Activity {
    /// The current unit's activity, else one named after `site`.
    pub fn current(site: &'static std::panic::Location<'static>) -> Self {
        Self::of_unit().unwrap_or_else(|| Self {
            kind: UnitKind::Pass,
            subject: format!("at {}:{}", site.file(), site.line()),
            named: None,
            learned: ActsFor::default(),
            waits: UnitWaits::default(),
        })
    }

    /// The current unit's activity, none outside a unit.
    pub fn of_unit() -> Option<Self> {
        (super::UNIT.try_with(|unit| unit.activity.clone()).ok()).flatten()
    }

    pub fn space(&self) -> Option<SpaceId> {
        self.learned.get().or_else(|| self.named.clone())
    }
}

impl std::fmt::Display for Activity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.kind, self.subject)
    }
}

/// Where a unit's work records the space it acts for once it learns it,
/// such as a request once it reads what its operation names. Clones share
/// it.
#[derive(Clone, Debug, Default)]
pub struct ActsFor(Arc<OnceLock<SpaceId>>);

impl ActsFor {
    /// Record that the unit acts for `space`.
    pub fn set(&self, space: SpaceId) {
        let _ = self.0.set(space);
    }

    pub fn get(&self) -> Option<SpaceId> {
        self.0.get().cloned()
    }
}
