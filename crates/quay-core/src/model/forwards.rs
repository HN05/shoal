//! The forwards of other machines' demos the user opened, one per demo of a
//! space. See `docs/design/quay.md`.
use std::collections::BTreeMap;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::{Kind, Running};

use super::{Load, Model};
use crate::effects::{DaemonEffect, Effect, ShellEffect};

#[derive(Debug, Clone, Default)]
pub(crate) struct Forwards(BTreeMap<(SpaceId, String), Forward>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Forward {
    /// The runtime is starting it; `open` says whether its location opens
    /// once it reports it.
    Starting { open: bool },
    /// It serves at `location`, of this machine.
    Running { location: String },
    /// It could not start, or stopped, for the reason given.
    Failed(String),
}

impl Forwards {
    pub(crate) fn get(&self, space: &SpaceId, name: &str) -> Option<&Forward> {
        self.0.get(&(space.clone(), name.to_owned()))
    }
}

impl Model {
    /// Open the demo `name` of `space`, which another machine runs, at its
    /// forward: at once while one runs, else once a new one reports where.
    pub(super) fn open_forwarded(&mut self, space: SpaceId, name: String) -> Vec<Effect> {
        let Some(kind) = self.listed_kind(&space, &name) else {
            return Vec::new();
        };
        let key = (space, name);
        match self.forwards.0.get(&key) {
            Some(Forward::Running { location }) => opens(kind, location.clone()),
            Some(Forward::Starting { .. }) => Vec::new(),
            None | Some(Forward::Failed(_)) => {
                let open = page(kind);
                self.forwards
                    .0
                    .insert(key.clone(), Forward::Starting { open });
                let (space, name) = key;
                vec![Effect::Daemon(DaemonEffect::ForwardDemo { space, name })]
            }
        }
    }

    /// Take what the runtime reports of the forward of `space`'s demo
    /// `name`: where it serves, or why it failed or stopped.
    pub(super) fn demo_forwarded(
        &mut self,
        space: SpaceId,
        name: String,
        result: Result<String, String>,
    ) -> Vec<Effect> {
        // A forward the core stopped reports nothing it keeps.
        let Some(forward) = self.forwards.0.get_mut(&(space, name)) else {
            return Vec::new();
        };
        let open = matches!(forward, Forward::Starting { open: true });
        match result {
            Ok(location) => {
                *forward = Forward::Running {
                    location: location.clone(),
                };
                match open {
                    true => vec![Effect::Shell(ShellEffect::OpenUrl(location))],
                    false => Vec::new(),
                }
            }
            Err(reason) => {
                *forward = Forward::Failed(reason);
                Vec::new()
            }
        }
    }

    /// Stop the forwards of `space`'s demos that its listing no longer
    /// shows.
    pub(super) fn stop_gone_forwards(&mut self, space: &SpaceId) -> Vec<Effect> {
        let Some(Load::Loaded(demos)) = self.ui.loads.demos.get(space) else {
            return Vec::new();
        };
        let listed = |name: &str| demos.iter().any(|demo| demo.launch.name == name);
        let gone: Vec<_> = (self.forwards.0.keys())
            .filter(|(of, name)| of == space && !listed(name))
            .cloned()
            .collect();
        let mut effects = Vec::new();
        for (space, name) in gone {
            if let Some(Forward::Failed(_)) = self.forwards.0.remove(&(space.clone(), name.clone()))
            {
                continue;
            }
            effects.push(Effect::Daemon(DaemonEffect::StopForward { space, name }));
        }
        effects
    }

    fn listed_kind(&self, space: &SpaceId, name: &str) -> Option<Kind> {
        let Some(Load::Loaded(demos)) = self.ui.loads.demos.get(space) else {
            return None;
        };
        let demo = demos
            .iter()
            .find(|demo: &&Running| demo.launch.name == name);
        demo.map(|demo| demo.kind)
    }
}

/// Whether a demo of `kind` opens as a page: a web demo, or a simulator
/// demo's viewer. A server demo's location is an address, which the row
/// shows.
fn page(kind: Kind) -> bool {
    matches!(kind, Kind::Web | Kind::Simulator)
}

fn opens(kind: Kind, location: String) -> Vec<Effect> {
    match page(kind) {
        true => vec![Effect::Shell(ShellEffect::OpenUrl(location))],
        false => Vec::new(),
    }
}

#[cfg(test)]
mod tests;
