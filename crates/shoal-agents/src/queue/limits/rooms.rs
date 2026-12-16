use crate::capacity::{self, JobCost, Room, Unfit};

/// What measured memory and disk leave for the starts of one admission
/// pass, as each start it admits takes its share.
pub(super) struct Rooms {
    agent: Room,
    /// What is left for a job's, a command's or a seed build's start.
    measured: Room,
    /// Whether the pass waits for the next reading after a start, as it does
    /// while it reads memory.
    paced: bool,
    /// Whether the pass admitted a start. Paced, no agent or job starts
    /// beside it, since the reading predates it.
    started: bool,
    /// Whether the pass admitted an agent or a job. Paced, no command starts
    /// beside it, since commands' room counts its memory only once the next
    /// pass reads it.
    unmeasured: bool,
}

impl Rooms {
    /// Rooms filled one start a pass where `paced`, or else start by start.
    pub(super) fn new(agent: Room, measured: Room, paced: bool) -> Self {
        Self {
            agent,
            measured,
            paced,
            started: false,
            unmeasured: false,
        }
    }

    pub(super) fn fits_agent(&self) -> Result<(), Unfit> {
        self.beside_starts()?;
        self.agent.fits_agent()
    }

    pub(super) fn fits_job(&self, cost: JobCost) -> Result<(), Unfit> {
        self.beside_starts()?;
        self.measured.fits_job(cost)
    }

    /// A grant already claimed its memory. A bid that displaces work
    /// can use the memory only a win frees.
    pub(super) fn fits_agent_without_more_memory(&self) -> Result<(), Unfit> {
        self.beside_starts()?;
        self.agent.fits_without_more_memory()
    }

    /// What holds back the bid for a job that fits only by displacing
    /// running work, as for an agent's start.
    pub(super) fn fits_displacing_job_bid(&self) -> Result<(), Unfit> {
        self.beside_starts()?;
        self.measured.fits_without_more_memory()
    }

    pub(super) fn fits_command(&self, expected: Option<u64>) -> Result<(), Unfit> {
        if self.paced && self.unmeasured {
            return Err(None);
        }
        self.measured.fits_measured(expected)
    }

    pub(super) fn measured_left(&self) -> Option<u64> {
        if self.paced && self.unmeasured {
            return None;
        }
        match self.measured {
            Room::Free { memory, .. } => Some(memory),
            Room::Unhealthy { .. } => Some(0),
            _ => None,
        }
    }

    /// Whether a job, command or seed build of `footprint`, where it is
    /// known, fits beside memory outside Shoal's work, and the bytes it may
    /// use where only its margin giving way lets it.
    pub(super) fn fits_beside_outside(
        &self,
        footprint: Option<capacity::Footprint>,
    ) -> Result<Option<u64>, Unfit> {
        self.measured.fits_beside_outside(footprint)
    }

    /// Take a start expected to use `memory`, or an agent's start without
    /// it, from both rooms. `slotted` says it is an agent or a job.
    pub(super) fn start(&mut self, memory: Option<u64>, slotted: bool) {
        self.agent = self.agent.clone().after_start(memory);
        self.measured = self.measured.clone().after_start(memory);
        self.started = true;
        self.unmeasured |= slotted;
    }

    /// What holds back an agent or a job beside the pass's starts.
    fn beside_starts(&self) -> Result<(), Unfit> {
        match self.paced && self.started {
            true => Err(None),
            false => Ok(()),
        }
    }
}

/// What holds back a light agent in `room`: only a critical or missing
/// reading, or low disk beside running work.
pub(super) fn light_hold(room: &Room) -> Unfit {
    match room {
        capacity::Room::Held(held) => Some(held.clone()),
        _ => None,
    }
}
