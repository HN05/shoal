//! Whether a start can go to a machine, and the weight it takes there, by
//! the mode and agent that machine's report resolves for it.
use super::{
    SkippedBy,
    snapshot::{AgentStart, Capacity, Fit, Launches, Machine, Mode, Request, Weight},
};

/// The mode a start takes where it names none and no label selects one.
pub const DEFAULT_MODE: &str = "worker";

/// How a start runs on a machine that fits it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fitting<'a> {
    pub weight: Weight,
    /// The origin of the repository it starts in there; none where its mode
    /// starts without one, so that repository's work is not its own.
    pub origin: Option<&'a str>,
}

/// The mode a start takes under a machine's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chosen<'a> {
    Mode(&'a Mode),
    /// The modes its labels select, which the machine asks to choose among
    /// on a terminal.
    Several(Vec<&'a Mode>),
}

impl Chosen<'_> {
    /// Heavy where it may be several modes, so the start never takes a
    /// light slot that a heavy choice would overrun.
    pub fn weight(&self) -> Weight {
        match self {
            Self::Mode(mode) => mode.weight,
            Self::Several(_) => Weight::Heavy,
        }
    }

    /// Whether `fit` admits it. Labels select only among the modes it
    /// admits, so several always fit.
    fn fits(&self, fit: Fit) -> bool {
        match self {
            Self::Mode(mode) => fit.admits(mode),
            Self::Several(_) => true,
        }
    }

    /// Whether it starts its space in a repository, as any of several may.
    fn in_repository(&self) -> bool {
        match self {
            Self::Mode(mode) => mode.repository,
            Self::Several(modes) => modes.iter().any(|mode| mode.repository),
        }
    }
}

impl Request {
    /// Why the start cannot go to `machine`, none when it can.
    pub fn unfit(&self, machine: &Machine) -> Option<SkippedBy> {
        self.fitting_on(machine).err()
    }

    /// The weight the start takes on `machine`, or why it cannot go there.
    pub fn weight_on(&self, machine: &Machine) -> Result<Weight, SkippedBy> {
        self.fitting_on(machine).map(|fitting| fitting.weight)
    }

    /// How the start runs on `machine`, or why it cannot go there.
    pub fn fitting_on(&self, machine: &Machine) -> Result<Fitting<'_>, SkippedBy> {
        let capacity = (machine.capacity.as_ref()).ok_or(SkippedBy::Undescribed)?;
        if capacity.paused.is_some() {
            return Err(SkippedBy::Paused);
        }
        if capacity.away {
            return Err(SkippedBy::Away);
        }
        self.registered_fitting(machine, capacity)
    }

    /// Whether `machine` fits the start by what it registered, its
    /// repositories, modes and agents, whether or not it admits new work
    /// now.
    pub fn fits_registered(&self, machine: &Machine) -> bool {
        (machine.capacity.as_ref())
            .is_some_and(|capacity| self.registered_fitting(machine, capacity).is_ok())
    }

    /// How the start runs on `machine` of `capacity` by what it
    /// registered, or why it cannot go there.
    fn registered_fitting(
        &self,
        machine: &Machine,
        capacity: &Capacity,
    ) -> Result<Fitting<'_>, SkippedBy> {
        match &self.agent {
            Some(start) => self.agent_fitting(start, machine, capacity),
            None => {
                self.repository_on(machine)?;
                Ok(Fitting {
                    weight: Weight::Heavy,
                    origin: self.origin.as_deref(),
                })
            }
        }
    }

    /// How `start` runs on `machine` of `capacity`, in a mode that must
    /// start the space the start calls for. The mode as the start's settings
    /// there define it decides that space, before a mode without a
    /// repository goes by the global config. A start in a repository goes
    /// only where that repository is, whatever its mode: a launch sent to a
    /// machine without it carries the repository's tracked config, which may
    /// define the mode otherwise, and placement never clones.
    fn agent_fitting(
        &self,
        start: &AgentStart,
        machine: &Machine,
        capacity: &Capacity,
    ) -> Result<Fitting<'_>, SkippedBy> {
        let launches = capacity.launches_in(self.origin.as_deref());
        let chosen = (start.mode_in(launches)).filter(|chosen| chosen.fits(start.fit));
        let in_repository = (chosen.as_ref()).map_or(self.origin.is_some(), Chosen::in_repository);
        if in_repository || self.origin.is_some() {
            self.repository_on(machine)?;
        }
        let (chosen, launches) = launched_under(chosen, launches, capacity);
        let chosen = chosen.ok_or(SkippedBy::NoMode)?;
        let agent = start.agent_in(launches).ok_or(SkippedBy::NoAgent)?;
        if !launches.agents.iter().any(|launched| launched == agent) {
            return Err(SkippedBy::NoAgent);
        }
        Ok(Fitting {
            weight: chosen.weight(),
            origin: self.origin.as_deref().filter(|_| in_repository),
        })
    }

    /// Refused where `machine` lacks the start's repository. The caller's
    /// machine has it, since the start found it there, unless only other
    /// machines register it; a start without one has it nowhere.
    fn repository_on(&self, machine: &Machine) -> Result<(), SkippedBy> {
        let found_here = machine.id == self.caller && !self.origin_elsewhere;
        let has = match self.origin.as_deref() {
            Some(origin) => found_here || machine.has_repository(origin),
            None => false,
        };
        has.then_some(()).ok_or(SkippedBy::NoRepository)
    }
}

/// The mode `chosen` among `launches` and what its start launches under: a
/// mode without a repository starts under the global config of `capacity`
/// alone, as `docs/design/chats.md` says, so its definition there decides;
/// none where that config lacks it.
fn launched_under<'a>(
    chosen: Option<Chosen<'a>>,
    launches: &'a Launches,
    capacity: &'a Capacity,
) -> (Option<Chosen<'a>>, &'a Launches) {
    match chosen {
        Some(Chosen::Mode(mode)) if !mode.repository => {
            let global = &capacity.launches;
            (global.mode(&mode.name).map(Chosen::Mode), global)
        }
        chosen => (chosen, launches),
    }
}

impl AgentStart {
    /// The mode it starts in under `launches`: the one it names, else the
    /// one its labels select among those it fits, else [`DEFAULT_MODE`].
    /// None where `launches` lacks that mode.
    pub fn mode_in<'a>(&self, launches: &'a Launches) -> Option<Chosen<'a>> {
        if let Some(named) = &self.mode {
            return launches.mode(named).map(Chosen::Mode);
        }
        let mut selected: Vec<&Mode> = (launches.modes.iter())
            .filter(|mode| self.fit.admits(mode))
            .filter(|mode| (mode.label.as_ref()).is_some_and(|label| self.labels.contains(label)))
            .collect();
        match selected.len() {
            0 => launches.mode(DEFAULT_MODE).map(Chosen::Mode),
            1 => Some(Chosen::Mode(selected.remove(0))),
            _ => Some(Chosen::Several(selected)),
        }
    }

    /// The tool it names, else the default `launches` names.
    pub fn agent_in<'a>(&'a self, launches: &'a Launches) -> Option<&'a str> {
        (self.agent.as_deref()).or(launches.default_agent.as_deref())
    }
}

impl Launches {
    fn mode(&self, name: &str) -> Option<&Mode> {
        self.modes.iter().find(|mode| mode.name == name)
    }
}

impl Machine {
    pub fn has_repository(&self, origin: &str) -> bool {
        (self.capacity.iter()).any(|capacity| capacity.registered(origin).is_some())
    }
}

impl Capacity {
    /// What a launch in the repository of `origin` starts, or outside a
    /// repository without one. A repository it has not reported, as the
    /// caller's may be, goes by what a launch outside one starts.
    pub fn launches_in(&self, origin: Option<&str>) -> &Launches {
        let registered = origin.and_then(|origin| self.registered(origin));
        registered.map_or(&self.launches, |registered| &registered.launches)
    }

    /// The agents it launches in the repository of `origin`, or outside a
    /// repository without one; none for a repository it has not reported.
    pub fn agents_in(&self, origin: Option<&str>) -> Option<&[String]> {
        match origin {
            Some(origin) => (self.registered(origin)).map(|r| &r.launches.agents[..]),
            None => Some(&self.launches.agents),
        }
    }
}

#[cfg(test)]
mod tests;
