use shoal_protocol::repository::OriginKey;
use shoal_protocol::{
    config::modes::ModeName,
    placement::{
        SkippedBy,
        snapshot::{
            AgentStart, CallerOnly, Capacity, Fit, Launches, Machine, Mode, Request, Weight,
        },
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fitting<'a> {
    pub weight: Weight,
    /// The origin of the repository it starts in there; none where its mode
    /// starts without one, so that repository's work is not its own.
    pub origin: Option<&'a OriginKey>,
    /// Whether it starts from that repository's seed there: a CI job, or a
    /// start whose mode makes a new worktree there with build outputs and
    /// copies no other worktree's files.
    pub seeded: bool,
}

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

    /// Labels select only among the modes it admits, so several always fit.
    fn fits(&self, fit: Fit) -> bool {
        match self {
            Self::Mode(mode) => fit.admits(mode),
            Self::Several(_) => true,
        }
    }

    fn makes_seeded_worktree(&self) -> bool {
        let seeded = |mode: &Mode| mode.worktree && mode.repository && mode.outputs().is_seeded();
        match self {
            Self::Mode(mode) => seeded(mode),
            Self::Several(modes) => modes.iter().any(|mode| seeded(mode)),
        }
    }

    fn in_repository(&self) -> bool {
        match self {
            Self::Mode(mode) => mode.repository,
            Self::Several(modes) => modes.iter().any(|mode| mode.repository),
        }
    }
}

pub trait Fits {
    fn unfit(&self, machine: &Machine) -> Option<SkippedBy>;

    fn weight_on(&self, machine: &Machine) -> Result<Weight, SkippedBy>;

    fn fitting_on(&self, machine: &Machine) -> Result<Fitting<'_>, SkippedBy>;

    /// Ignores whether the machine admits new work now.
    fn fits_registered(&self, machine: &Machine) -> bool;
}

impl Fits for Request {
    fn unfit(&self, machine: &Machine) -> Option<SkippedBy> {
        self.fitting_on(machine).err()
    }

    fn weight_on(&self, machine: &Machine) -> Result<Weight, SkippedBy> {
        self.fitting_on(machine).map(|fitting| fitting.weight)
    }

    fn fitting_on(&self, machine: &Machine) -> Result<Fitting<'_>, SkippedBy> {
        let capacity = (machine.capacity.as_ref()).ok_or(SkippedBy::Undescribed)?;
        if capacity.paused.is_some() {
            return Err(SkippedBy::Paused);
        }
        if capacity.away {
            return Err(SkippedBy::Away);
        }
        registered_fitting(self, machine, capacity)
    }

    fn fits_registered(&self, machine: &Machine) -> bool {
        (machine.capacity.as_ref())
            .is_some_and(|capacity| registered_fitting(self, machine, capacity).is_ok())
    }
}

fn registered_fitting<'a>(
    request: &'a Request,
    machine: &Machine,
    capacity: &Capacity,
) -> Result<Fitting<'a>, SkippedBy> {
    match &request.agent {
        Some(start) => agent_fitting(request, start, machine, capacity),
        None => {
            repository_on(request, machine)?;
            Ok(Fitting {
                weight: Weight::Heavy,
                origin: request.origin.as_ref(),
                seeded: true,
            })
        }
    }
}

/// The mode must start the space the start calls for, as the start's settings
/// there define the mode, before a mode without a repository goes by the
/// global config. A start in a repository goes only where that repository
/// is, whatever its mode: a launch sent to a machine without it carries the
/// repository's tracked config, which may define the mode otherwise, and
/// placement never clones. A heavy start never goes to a machine that runs no
/// heavy agents, where it would wait for good.
fn agent_fitting<'a>(
    request: &'a Request,
    start: &AgentStart,
    machine: &Machine,
    capacity: &Capacity,
) -> Result<Fitting<'a>, SkippedBy> {
    let origin = request.origin.as_ref();
    let launches = capacity.launches_in(origin);
    let chosen = mode_in(start, launches).filter(|chosen| chosen.fits(start.fit));
    let in_repository = (chosen.as_ref()).map_or(origin.is_some(), Chosen::in_repository);
    if in_repository || origin.is_some() {
        repository_on(request, machine)?;
    }
    let (chosen, launches) = launched_under(chosen, launches, capacity);
    let chosen = chosen.ok_or(SkippedBy::NoMode)?;
    let agent = start.agent_in(launches).ok_or(SkippedBy::NoAgent)?;
    if !launches.agents.iter().any(|launched| launched == agent) {
        return Err(SkippedBy::NoAgent);
    }
    let weight = chosen.weight();
    if weight == Weight::Heavy && capacity.max_heavy_agents == Some(0) {
        return Err(SkippedBy::NoHeavyAgents);
    }
    let copies = request.caller_only.contains(&CallerOnly::Worktree);
    Ok(Fitting {
        weight,
        origin: origin.filter(|_| in_repository),
        seeded: in_repository && chosen.makes_seeded_worktree() && !copies,
    })
}

/// Refused where `machine` lacks the repository of `request`. The caller's
/// machine has it, since the start found it there, unless only other
/// machines register it; a start without one has it nowhere.
fn repository_on(request: &Request, machine: &Machine) -> Result<(), SkippedBy> {
    let found_here = machine.id == request.caller && !request.origin_elsewhere;
    let has = match request.origin.as_ref() {
        Some(origin) => found_here || machine.has_repository(origin),
        None => false,
    };
    has.then_some(()).ok_or(SkippedBy::NoRepository)
}

/// The mode `chosen` among `launches` and what its start launches under: a
/// mode without a repository starts under the global config of `capacity`
/// alone, as `docs/design/spaces.md` says, so its definition there decides;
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

/// The mode `start` starts in under `launches`: the one it names, else the
/// one its labels select among those it fits, else [`ModeName::DEFAULT`].
/// None where `launches` lacks that mode.
fn mode_in<'a>(start: &AgentStart, launches: &'a Launches) -> Option<Chosen<'a>> {
    if let Some(named) = &start.mode {
        return launches.mode(named).map(Chosen::Mode);
    }
    let mut selected: Vec<&Mode> = (launches.modes.iter())
        .filter(|mode| start.fit.admits(mode))
        .filter(|mode| (mode.label.as_ref()).is_some_and(|label| start.labels.contains(label)))
        .collect();
    match selected.len() {
        0 => launches.mode(ModeName::DEFAULT.as_str()).map(Chosen::Mode),
        1 => Some(Chosen::Mode(selected.remove(0))),
        _ => Some(Chosen::Several(selected)),
    }
}

#[cfg(test)]
mod tests;
